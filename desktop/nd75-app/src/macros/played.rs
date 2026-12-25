//! Macros as the app writes them, played by the real firmware. Needs
//! `ND75_FIRMWARE`; run with `-- --include-ignored`.

use super::rekey::{self, Job};
use super::{export_json, import_json, Macro};
use nd75_data::layout::{layout, Variant};
use nd75_data::legends::LegendSet;
use nd75_data::typing::text_to_steps;
use nd75_emu::{find_firmware, Emu, Emulator};
use nd75_protocol::dongle::Dongle;
use nd75_protocol::keymap::{patch_slot, Layer9};
use nd75_protocol::macros::{
    decode_macros, encoded_len, packets_needed, MacroStep, RunMode, StepKind, MAX_PACKETS,
    MAX_STEPS,
};
use nd75_protocol::perkey::led_slot;
use nd75_protocol::shadow::Shadow;
use nd75_protocol::{Layer, Nd75Device};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct Board {
    emu: Emulator,
    device: Nd75Device,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Board {
    fn new() -> Self {
        let path = std::env::var_os("ND75_FIRMWARE").expect("set ND75_FIRMWARE");
        let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
        let mut e = Emu::new(find_firmware(&file).expect("no V1.03 image"));
        e.run_ms(3000);
        let emu = Emulator::new(e);
        let (control, screen) = emu.open();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (emu, stop) = (emu.clone(), stop.clone());
            move || {
                while !stop.load(Ordering::Relaxed) {
                    emu.lock().run_ms(2);
                    std::thread::sleep(std::time::Duration::from_micros(100));
                }
            }
        });
        let mut device = Nd75Device::new(control, Some(screen));
        device.firmware_version().unwrap();
        Board {
            emu,
            device,
            stop,
            thread: Some(thread),
        }
    }

    fn write(&mut self, list: &[Macro]) {
        let job = Job {
            list: list.to_vec(),
            synced: true,
            old: None,
            bind: None,
        };
        let backup = |_: &Layer9, _: &Layer9| Ok(PathBuf::new());
        let out = rekey::write(&mut self.device, &job, &backup);
        assert_eq!(out.error, None);
        let back = decode_macros(&self.device.read_macros().unwrap()).unwrap();
        assert_eq!(back, job.steps(), "read back");
    }

    /// Gives keys (by printed label) a macro, as picking it in Keymap does.
    fn bind(&mut self, list: &[Macro], keys: &[(&str, usize)]) {
        let mut map = self.device.read_keymap_raw(Layer::Base).unwrap();
        for (label, n) in keys {
            let m = &list[*n];
            let count = if m.mode == RunMode::PlayTimes {
                m.count
            } else {
                0
            };
            map = patch_slot(&map, slot(label), [6, *n as u8, m.mode as u8, count]);
        }
        self.device.write_keymap_raw(Layer::Base, &map).unwrap();
        self.emu.lock().run_ms(100);
    }

    /// Fn and a key, as on the keyboard.
    fn chord(&self, label: &str) {
        for (l, down) in [("FN", true), (label, true), (label, false), ("FN", false)] {
            let mut e = self.emu.lock();
            e.key(led_slot(slot(l)).unwrap_or(slot(l)), down);
            e.run_ms(60);
        }
    }

    /// Press and release the key at these times (ms, `true` = down) and give
    /// every report sent in `ms`, with when it came.
    fn play(&self, label: &str, edges: &[(u64, bool)], ms: u64) -> Vec<(u64, usize, Vec<u8>)> {
        let mut e = self.emu.lock();
        e.host.reports.iter_mut().for_each(|r| r.clear());
        let key = led_slot(slot(label)).unwrap_or(slot(label));
        let mut out = Vec::new();
        for t in 0..ms {
            for (_, down) in edges.iter().filter(|x| x.0 == t) {
                e.key(key, *down);
            }
            e.run_ms(1);
            for (i, r) in e.host.reports.iter_mut().enumerate() {
                out.extend(r.drain(..).map(|r| (t, i, r)));
            }
        }
        assert_eq!(e.stopped(), None);
        assert_eq!(e.restarts(), 0);
        out
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn slot(label: &str) -> usize {
    layout(Variant::Iso)
        .keys
        .iter()
        .find(|k| k.label == label)
        .unwrap()
        .slot
}

fn step(kind: StepKind, usage: u8, down: bool, ms: u32) -> MacroStep {
    MacroStep {
        usage,
        down,
        delay: (ms / 10) as u16,
        kind,
    }
}

fn key(usage: u8, down: bool, ms: u32) -> MacroStep {
    step(StepKind::Key, usage, down, ms)
}

fn named(name: &str, steps: Vec<MacroStep>, mode: RunMode, count: u8) -> Macro {
    Macro {
        name: name.into(),
        steps,
        mode,
        count,
        slot: None,
        waiting: Vec::new(),
    }
}

/// Keys going down in the boot report, in order, with when.
fn downs(reports: &[(u64, usize, Vec<u8>)]) -> Vec<(u64, u8)> {
    let mut held = Vec::new();
    let mut out = Vec::new();
    for (t, i, r) in reports {
        if *i != 1 {
            continue;
        }
        let now: Vec<u8> = r[2..].iter().copied().filter(|k| *k != 0).collect();
        out.extend(now.iter().filter(|k| !held.contains(*k)).map(|k| (*t, *k)));
        held = now;
    }
    out
}

fn usages(reports: &[(u64, usize, Vec<u8>)]) -> Vec<u8> {
    downs(reports).iter().map(|d| d.1).collect()
}

fn press(at: u64) -> [(u64, bool); 2] {
    [(at, true), (at + 30, false)]
}

/// The keyboard counts its own loop's milliseconds, a little slow when busy.
fn near(got: u64, want: u64) -> bool {
    got + 8 >= want && got <= want + want / 50 + 8
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn steps_play_in_order_and_on_time() {
    let mut b = Board::new();
    let typed = text_to_steps("Hi 5", LegendSet::default()).steps;
    let slow = vec![
        key(4, true, 100),
        key(4, false, 500),
        key(5, true, 1500),
        key(5, false, 70_000),
        key(6, true, 30),
        key(6, false, 10),
    ];
    let mouse = vec![
        step(StepKind::Mouse, 1, true, 50),
        step(StepKind::Mouse, 1, false, 100),
        step(StepKind::Wheel, 0xff, true, 100),
        step(StepKind::Wheel, 0x01, true, 100),
        step(StepKind::Mouse, 2, true, 50),
        step(StepKind::Mouse, 2, false, 10),
    ];
    let list = vec![
        named("typed", typed, RunMode::PlayOnce, 1),
        named("slow", slow, RunMode::PlayOnce, 1),
        named("mouse", mouse, RunMode::PlayOnce, 1),
    ];
    b.write(&list);
    b.bind(&list, &[("Q", 0), ("W", 1), ("E", 2)]);

    let r = b.play("Q", &press(0), 2000);
    assert_eq!(usages(&r), [0x0b, 0x0c, 0x2c, 0x22]);
    let shifted: Vec<u8> = r
        .iter()
        .filter(|x| x.2[2] == 0x0b)
        .map(|x| x.2[0])
        .collect();
    assert_eq!(shifted[0], 2, "the H is a capital");

    // Waits of 0.1, 0.5, 1.5 and 70 seconds.
    let r = b.play("W", &press(0), 73_000);
    let d = downs(&r);
    assert_eq!(usages(&r), [4, 5, 6]);
    assert!(near(d[1].0 - d[0].0, 600), "{d:?}");
    assert!(near(d[2].0 - d[1].0, 71_500), "{d:?}");

    let r = b.play("E", &press(0), 1000);
    let mouse: Vec<(u8, u8)> = r
        .iter()
        .filter(|x| x.1 == 2)
        .map(|x| (x.2[1], x.2[4]))
        .collect();
    let wanted = [
        (1, 0),
        (0, 0),
        (0, 0xff),
        (0, 0),
        (0, 1),
        (0, 0),
        (2, 0),
        (0, 0),
    ];
    let mut got = mouse.clone();
    got.dedup();
    assert!(
        wanted
            .iter()
            .filter(|w| **w != (0, 0))
            .eq(got.iter().filter(|g| **g != (0, 0))),
        "{mouse:?}"
    );
    assert_eq!(mouse.iter().filter(|m| m.1 != 0).count(), 2, "{mouse:?}");
    assert_eq!(mouse.last(), Some(&(0, 0)));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn every_run_mode_behaves_as_named() {
    let mut b = Board::new();
    let tap = |u| vec![key(u, true, 40), key(u, false, 40)];
    let two = vec![
        key(4, true, 40),
        key(4, false, 40),
        key(5, true, 40),
        key(5, false, 40),
    ];
    let list = vec![
        named("once", tap(4), RunMode::PlayOnce, 1),
        named("three", tap(4), RunMode::PlayTimes, 3),
        named("most", tap(4), RunMode::PlayTimes, 255),
        named("toggle", tap(4), RunMode::StopOnNextPress, 1),
        named("held", tap(4), RunMode::ReleaseToStop, 1),
        named("click", two, RunMode::ClickToPlay, 1),
    ];
    b.write(&list);
    let keys = [("Q", 0), ("W", 1), ("E", 2), ("R", 3), ("T", 4), ("Y", 5)];
    b.bind(&list, &keys);

    let count = |r: Vec<(u64, usize, Vec<u8>)>| downs(&r).len();
    // Holding the key doesn't repeat a macro that plays once.
    assert_eq!(count(b.play("Q", &[(0, true), (900, false)], 1000)), 1);
    assert_eq!(count(b.play("W", &press(0), 1500)), 3);
    assert_eq!(count(b.play("E", &press(0), 25_000)), 255);
    let r = b.play("R", &[press(0), press(1000)].concat(), 2000);
    let d = downs(&r);
    assert!(d.len() > 8 && d.len() < 25, "{d:?}");
    assert!(d.last().unwrap().0 < 1050, "{d:?}");
    let r = b.play("T", &[(0, true), (1000, false)], 2000);
    let d = downs(&r);
    assert!(d.len() > 8, "{d:?}");
    assert!(d.last().unwrap().0 < 1100, "{d:?}");
    assert_eq!(r.last().unwrap().2, vec![0; 8]);
    // Click to play: each press and each release is one step.
    let r = b.play("Y", &[press(0), press(500)].concat(), 1000);
    let boot: Vec<(u64, u8)> = r.iter().map(|x| (x.0, x.2[2])).collect();
    let steps: Vec<u8> = boot.iter().map(|x| x.1).collect();
    assert_eq!(steps, [4, 0, 5, 0], "{boot:?}");
    assert!(boot[1].0 >= 30 && boot[2].0 >= 500, "{boot:?}");
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_largest_macros_are_written_and_played() {
    let mut b = Board::new();
    // One macro of the most events there can be.
    let long: Vec<MacroStep> = (0..MAX_STEPS / 2)
        .flat_map(|i| {
            let u = 4 + (i % 26) as u8;
            [key(u, true, 10), key(u, false, 10)]
        })
        .collect();
    assert_eq!(encoded_len(&long), MAX_STEPS);
    // And a second that fills the rest of the space.
    let mut list = vec![
        named("long", long.clone(), RunMode::PlayOnce, 1),
        named("rest", Vec::new(), RunMode::PlayOnce, 1),
    ];
    for i in 0.. {
        let u = 4 + (i % 26) as u8;
        let mut more = list[1].steps.clone();
        more.extend([key(u, true, 10), key(u, false, 10)]);
        if packets_needed(&[long.clone(), more.clone()]) > MAX_PACKETS {
            break;
        }
        list[1].steps = more;
    }
    let rest = list[1].steps.len() / 2;
    assert!(rest > 20, "{rest}");
    b.write(&list);
    let last = list.len() - 1;
    b.bind(&list, &[("Q", 0), ("W", last)]);
    let want: Vec<u8> = (0..MAX_STEPS / 2).map(|i| 4 + (i % 26) as u8).collect();
    assert_eq!(usages(&b.play("Q", &press(0), 4000)), want);
    let want: Vec<u8> = (0..rest).map(|i| 4 + (i % 26) as u8).collect();
    assert_eq!(usages(&b.play("W", &press(0), 4000)), want);
    // Exported and imported again, it is the same.
    assert_eq!(
        import_json(&export_json(&list[..1])).unwrap()[0].steps,
        long
    );
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn deleting_a_macro_leaves_the_other_keys_playing_their_own() {
    let mut b = Board::new();
    let list: Vec<Macro> = (0..3)
        .map(|i| {
            let mut m = named(
                &format!("m{i}"),
                vec![key(4 + i, true, 20), key(4 + i, false, 20)],
                RunMode::PlayOnce,
                1,
            );
            m.slot = None;
            m
        })
        .collect();
    b.write(&list);
    b.bind(&list, &[("Q", 0), ("W", 1), ("E", 2)]);
    let mut rest = list.clone();
    for (i, m) in rest.iter_mut().enumerate() {
        m.slot = Some(i as u8);
    }
    rest.remove(0);
    b.write(&rest);
    let types = |label| usages(&b.play(label, &press(0), 400));
    // Q is itself again, W and E still play what they did.
    assert_eq!(types("Q"), [0x14]);
    assert_eq!(types("W"), [5]);
    assert_eq!(types("E"), [6]);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn keys_follow_their_macros_when_written_over_2_4g() {
    let path = std::env::temp_dir().join(format!("nd75-rekey-shadow-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut b = Board::new();
    b.device.set_shadow(Shadow::load(path.clone()));
    let tap = |u| vec![key(u, true, 20), key(u, false, 20)];
    let list = vec![
        named("a", tap(4), RunMode::PlayOnce, 1),
        named("b", tap(5), RunMode::PlayOnce, 1),
    ];
    b.write(&list);
    b.bind(&list, &[("Q", 0), ("W", 1)]);
    // What the cable saw is what the app knows over 2.4G.
    b.device.read_keymap_raw(Layer::Base).unwrap();
    b.device.read_keymap_raw(Layer::Fn).unwrap();

    b.chord("R");
    let link = Dongle::over(b.emu.open_dongle());
    let mut air = Nd75Device::new_radio(link, Shadow::load(path.clone()));
    std::thread::sleep(std::time::Duration::from_secs(1));
    air.firmware_version().unwrap();
    let mut rest = list.clone();
    for (i, m) in rest.iter_mut().enumerate() {
        m.slot = Some(i as u8);
    }
    rest.remove(0);
    let job = Job {
        list: rest,
        synced: true,
        old: None,
        bind: None,
    };
    let out = rekey::write(&mut air, &job, &|_, _| Ok(PathBuf::new()));
    assert_eq!((out.error, out.keys), (None, 2));

    b.chord("T");
    b.emu.lock().run_ms(2000);
    assert_eq!(usages(&b.play("W", &press(0), 400)), [5]);
    assert_eq!(usages(&b.play("Q", &press(0), 400)), [0x14]);
    let _ = std::fs::remove_file(&path);
}
