//! Runs the real firmware. Set `ND75_FIRMWARE` to the V1.03 image (or the
//! updater that carries it) and run with `-- --include-ignored`.

use nd75_emu::{find_firmware, Emu, Emulator, LCD_H, LCD_W};
use nd75_protocol::config::{time_sync_payload, ClockTime};
use nd75_protocol::keymap::{encode_binding, patch_slot, read_slot_bytes};
use nd75_protocol::macros::{decode_macros, encode_macros, MacroStep, RunMode, StepKind};
use nd75_protocol::perkey::has_led;
use nd75_protocol::rgb::{Color, RgbState, DEFAULT_RGB_STATE, MODE_OFF, MODE_PER_KEY};
use nd75_protocol::settings_page::Flag;
use nd75_protocol::tft::{rgba_to_rgb565, FRAME_BYTES};
use nd75_protocol::{KeyBinding, KeyPage, Layer, Nd75Device};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Matrix positions (column, row), as tools/fw/session.py names them.
const A: (usize, usize) = (1, 3);
const B: (usize, usize) = (6, 4);
const R: (usize, usize) = (4, 2);
const T: (usize, usize) = (5, 2);
const F1: (usize, usize) = (1, 0);
const FN: (usize, usize) = (10, 5);
const LSHIFT: (usize, usize) = (0, 4);
const LGUI: (usize, usize) = (1, 5);
/// The row of letters from Q.
const TOP: [(usize, usize); 10] = [
    (1, 2),
    (2, 2),
    (3, 2),
    (4, 2),
    (5, 2),
    (6, 2),
    (7, 2),
    (8, 2),
    (9, 2),
    (10, 2),
];

/// A started keyboard and the slot of each matrix position.
struct Board {
    emu: Emu,
    firmware: Vec<u8>,
}

fn board() -> Board {
    let path = std::env::var_os("ND75_FIRMWARE").expect("set ND75_FIRMWARE");
    let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
    let firmware = find_firmware(&file).expect("no V1.03 image in ND75_FIRMWARE");
    let mut emu = Emu::new(firmware.clone());
    emu.run_ms(3000);
    let mut b = Board { emu, firmware };
    b.drain();
    b.ok();
    b
}

fn slot(firmware: &[u8], (column, row): (usize, usize)) -> usize {
    usize::from(firmware[0x1462C + column * 8 + row])
}

impl Board {
    fn slot(&self, key: (usize, usize)) -> usize {
        slot(&self.firmware, key)
    }

    fn ok(&self) {
        assert_eq!(self.emu.stopped(), None);
        assert_eq!(self.emu.restarts(), 0);
    }

    fn drain(&mut self) {
        self.emu.host.reports.iter_mut().for_each(|r| r.clear());
    }

    fn press(&mut self, key: (usize, usize)) {
        self.emu.key(self.slot(key), true);
        self.emu.run_ms(60);
    }

    fn release(&mut self, key: (usize, usize)) {
        self.emu.key(self.slot(key), false);
        self.emu.run_ms(60);
    }

    fn reports(&mut self, endpoint: usize) -> Vec<Vec<u8>> {
        self.emu.host.reports[endpoint].drain(..).collect()
    }

    fn live(self) -> Live {
        let emu = Emulator::new(self.emu);
        let (control, screen) = emu.open();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (emu, stop) = (emu.clone(), stop.clone());
            move || {
                while !stop.load(Ordering::Relaxed) {
                    emu.lock().run_ms(2);
                    std::thread::sleep(Duration::from_micros(100));
                }
            }
        });
        let mut device = Nd75Device::new(control, Some(screen));
        // Tells the device which keymap numbering this firmware uses.
        device.firmware_version().unwrap();
        Live {
            emu,
            device,
            firmware: self.firmware,
            stop,
            thread: Some(thread),
        }
    }
}

/// A keyboard running on its own thread, opened the way the app opens one.
struct Live {
    emu: Emulator,
    device: Nd75Device,
    firmware: Vec<u8>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Live {
    fn slot(&self, key: (usize, usize)) -> usize {
        slot(&self.firmware, key)
    }

    /// Lets emulated time pass, then checks nothing broke.
    fn run(&self, ms: u64) {
        let mut e = self.emu.lock();
        e.run_ms(ms);
        assert_eq!(e.stopped(), None);
    }

    /// Press and release a key; the reports it gave on one endpoint.
    fn tap(&self, key: (usize, usize), endpoint: usize, ms: u64) -> Vec<Vec<u8>> {
        let mut e = self.emu.lock();
        e.host.reports[endpoint].clear();
        e.key(self.slot(key), true);
        e.run_ms(60);
        e.key(self.slot(key), false);
        e.run_ms(ms);
        assert_eq!(e.stopped(), None);
        e.host.reports[endpoint].drain(..).collect()
    }

    /// The lights of every key that has one, by slot.
    fn lights(&self) -> Vec<(usize, [u8; 3])> {
        let e = self.emu.lock();
        (0..126)
            .filter(|s| has_led(*s))
            .map(|s| (s, e.light(s)))
            .collect()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn boot_report(modifiers: u8, keys: &[u8]) -> Vec<u8> {
    let mut r = vec![0; 8];
    r[0] = modifiers;
    r[2..2 + keys.len()].copy_from_slice(keys);
    r
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn key_presses_reach_the_computer() {
    let mut b = board();
    b.press(A);
    assert_eq!(b.reports(1), [boot_report(0, &[4])]);
    b.release(A);
    assert_eq!(b.reports(1), [boot_report(0, &[])]);
    b.press(LSHIFT);
    b.press(A);
    assert_eq!(b.reports(1).last(), Some(&boot_report(2, &[4])));
    b.release(A);
    b.release(LSHIFT);
    b.drain();
    // Fn held: F1 sends the media player usage, not F1.
    b.press(FN);
    b.press(F1);
    assert_eq!(b.reports(2), [vec![3, 0x83, 1]]);
    b.release(F1);
    b.release(FN);
    assert_eq!(b.reports(2), [vec![3, 0, 0]]);
    assert!(b.reports(1).is_empty());
    b.ok();
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn many_keys_at_once() {
    let mut b = board();
    for k in TOP {
        b.press(k);
    }
    let boot = b.reports(1).pop().unwrap();
    let nkro = b.reports(2).pop().unwrap();
    assert_eq!(nkro[0], 1);
    // Byte 1 of the bitmap report starts at usage 0.
    let held: Vec<u8> = (0..(nkro.len() - 1) * 8)
        .filter(|u| nkro[1 + u / 8] >> (u % 8) & 1 != 0)
        .map(|u| u as u8)
        .chain(boot[2..].iter().copied().filter(|u| *u != 0))
        .collect();
    let mut held = held;
    held.sort_unstable();
    // Q W E R T Y U I O P
    assert_eq!(held, [8, 12, 18, 19, 20, 21, 23, 24, 26, 28]);
    for k in TOP {
        b.release(k);
    }
    assert_eq!(b.reports(1).pop(), Some(boot_report(0, &[])));
    assert!(b.reports(2).pop().unwrap()[1..].iter().all(|x| *x == 0));
    b.ok();
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn device_info_and_keymap() {
    let b = board();
    let mut l = b.live();
    let info = l.device.firmware_version().unwrap();
    assert_eq!(
        (info.version.as_str(), &info.raw[8..10]),
        ("V13", &[3, 1][..])
    );
    // The keyboard takes the next command at once.
    assert!(l.device.battery_level().unwrap().is_some());

    let slot = l.slot(A);
    let before = l.device.read_keymap_raw(Layer::Base).unwrap();
    let bytes = encode_binding(&KeyBinding::key(5));
    let target = patch_slot(&before, slot, bytes);
    l.device.write_keymap_raw(Layer::Base, &target).unwrap();
    let after = l.device.read_keymap_raw(Layer::Base).unwrap();
    assert_eq!(read_slot_bytes(&after, slot), bytes);
    assert_eq!(after, target);
    assert_eq!(l.tap(A, 1, 60)[0], boot_report(0, &[5]));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn lighting_and_per_key_colours() {
    let b = board();
    let mut l = b.live();
    let green = RgbState {
        mode: 0,
        color: Color { r: 0, g: 255, b: 0 },
        ..DEFAULT_RGB_STATE
    };
    l.device.set_rgb_state(&green).unwrap();
    assert_eq!(l.device.read_rgb_state().unwrap(), green);
    l.run(500);
    let lights = l.lights();
    assert!(lights.len() > 70);
    for (s, c) in lights {
        assert!(c[0] == 0 && c[1] > 0 && c[2] == 0, "slot {s}: {c:?}");
    }

    l.device
        .set_rgb_state(&RgbState {
            mode: MODE_OFF,
            ..green
        })
        .unwrap();
    l.run(500);
    assert!(l.lights().iter().all(|(_, c)| *c == [0; 3]));

    let (a, b) = (l.slot(A), l.slot(B));
    l.device
        .set_rgb_state(&RgbState {
            mode: MODE_PER_KEY,
            ..green
        })
        .unwrap();
    let page = l
        .device
        .set_perkey(&[(a, Some([255, 0, 0])), (b, Some([0, 0, 255]))])
        .unwrap();
    assert_eq!(l.device.read_perkey().unwrap(), page);
    l.run(500);
    for (s, c) in l.lights() {
        let want = [s == a, false, s == b];
        assert_eq!(c.map(|v| v > 0), want, "slot {s}: {c:?}");
    }
}

fn step(usage: u8, down: bool) -> MacroStep {
    MacroStep {
        usage,
        down,
        delay: 2,
        kind: StepKind::Key,
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn macros() {
    let b = board();
    let mut l = b.live();
    let typed = vec![
        step(11, true),
        step(11, false),
        step(12, true),
        step(12, false),
    ];
    let other = vec![step(4, true), step(4, false)];
    let packets = encode_macros(&[other.clone(), typed.clone()]).unwrap();
    l.device.write_macros(&packets).unwrap();
    let back = decode_macros(&l.device.read_macros().unwrap()).unwrap();
    assert_eq!(back, [other, typed]);

    let slot = l.slot(A);
    let play = KeyBinding {
        page: KeyPage::Macro,
        usage_low: 1,
        usage_high: RunMode::PlayOnce as u8,
        modifiers: 0,
    };
    let map = l.device.read_keymap_raw(Layer::Base).unwrap();
    let map = patch_slot(&map, slot, encode_binding(&play));
    l.device.write_keymap_raw(Layer::Base, &map).unwrap();
    l.run(100);
    let mut reports = l.tap(A, 1, 300);
    reports.dedup();
    let want = [&[11][..], &[], &[12], &[]].map(|k| boot_report(0, k));
    assert_eq!(reports, want);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn settings_clock_and_power_cycle() {
    let b = board();
    let mut l = b.live();
    assert_eq!(l.device.set_debounce(4).unwrap(), 4);
    assert_eq!(l.device.set_sleep(1).unwrap(), 1);
    assert_eq!(
        l.device.set_flag(Flag::WinLock, true).unwrap(),
        [true, false, false, false]
    );
    l.run(100);
    {
        let e = l.emu.lock();
        assert_eq!((e.peek(0x51), e.peek(0xEE)), (4, 1));
    }
    assert!(l.tap(LGUI, 1, 60).iter().all(|r| *r == boot_report(0, &[])));

    let t = ClockTime {
        year: 2031,
        month: 7,
        day: 9,
        hour: 13,
        minute: 45,
        second: 10,
        weekday: 3,
    };
    l.device.write_config(&time_sync_payload(&t)).unwrap();
    l.run(100);
    let now = l.emu.lock().time();
    // The firmware leaves the weekday as it was.
    assert_eq!(
        (now.year, now.month, now.day, now.hour, now.minute),
        (31, 7, 9, 13, 45)
    );
    assert!((10..20).contains(&now.second));

    let slot = l.slot(A);
    let map = l.device.read_keymap_raw(Layer::Base).unwrap();
    let map = patch_slot(&map, slot, encode_binding(&KeyBinding::key(5)));
    l.device.write_keymap_raw(Layer::Base, &map).unwrap();
    l.run(100);
    {
        let mut e = l.emu.lock();
        e.power_cycle();
        e.run_ms(3000);
        assert_eq!(e.stopped(), None);
        assert_eq!((e.peek(0x51), e.peek(0xEE), e.time().year), (4, 1, 31));
    }
    l.device.firmware_version().unwrap();
    assert_eq!(l.device.read_keymap_raw(Layer::Base).unwrap(), map);
    assert_eq!(l.tap(A, 1, 60)[0], boot_report(0, &[5]));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_new_keyboard_takes_over_the_memory() {
    let b = board();
    let mut l = b.live();
    let green = RgbState {
        mode: 0,
        color: Color { r: 0, g: 255, b: 0 },
        ..DEFAULT_RGB_STATE
    };
    l.device.set_rgb_state(&green).unwrap();
    l.run(3000);
    let saved = l.emu.lock().memory();

    let mut e = Emu::new(l.firmware.clone());
    assert!(e.restore(&saved));
    e.run_ms(4000);
    assert_eq!((e.stopped(), e.link_mode()), (None, 0));
    let [r, g, b] = e.light(l.slot(A));
    assert!(r == 0 && g > 0 && b == 0, "{r} {g} {b}");
}

/// A frame in three bands, and the RGB565 values the screen should show.
fn frame(n: u8) -> (Vec<u8>, Vec<u16>) {
    let mut rgba = Vec::new();
    for y in 0..LCD_H {
        for x in 0..LCD_W {
            let mut p = [0, 0, 0, 255];
            p[(y / 80 + usize::from(n)) % 3] = 255 - x as u8;
            rgba.extend(p);
        }
    }
    let bytes = rgba_to_rgb565(&rgba);
    let words = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    (bytes, words)
}

fn shows(l: &Live, want: &[u16]) -> bool {
    l.emu.lock().screen() == want
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn screen_upload() {
    let b = board();
    let mut l = b.live();
    let (bytes, one) = frame(0);
    assert_eq!(bytes.len(), FRAME_BYTES);
    let mut sent = 0;
    l.device
        .upload_image(&bytes, &[100], &mut |i, _| sent = i)
        .unwrap();
    assert_eq!(sent, 16);
    assert_eq!(l.emu.lock().flash_chip()[0x74_0100..][..FRAME_BYTES], bytes);
    l.run(500);
    assert!(shows(&l, &one));

    let frames: Vec<_> = (0..3).map(frame).collect();
    let bytes: Vec<u8> = frames.iter().flat_map(|f| f.0.clone()).collect();
    l.device
        .upload_image(&bytes, &[100, 100, 100], &mut |_, _| {})
        .unwrap();
    // Each of the three turns up.
    let mut seen = [false; 3];
    for _ in 0..60 {
        l.run(20);
        for (s, f) in seen.iter_mut().zip(&frames) {
            *s |= shows(&l, &f.1);
        }
    }
    assert_eq!(seen, [true; 3]);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_radio_link() {
    let mut b = board();
    b.press(FN);
    b.press(R);
    b.release(R);
    b.release(FN);
    assert_eq!(b.emu.link_mode(), 2);
    b.emu.run_ms(6000);
    b.ok();
    // Linked, and the result has given way to the menu.
    assert_eq!((b.emu.peek(0xEB), b.emu.peek(0x1D9)), (1, 2));
    b.drain();
    b.press(A);
    b.release(A);
    let keys: Vec<_> = b
        .emu
        .radio_frames()
        .iter()
        .filter(|f| f[0] == 0xA1)
        .collect();
    assert!(keys.iter().any(|f| f[3] == 4), "{keys:02x?}");
    assert_eq!(keys.last().map(|f| f[3]), Some(0));
    assert!(b.reports(1).is_empty(), "nothing over the cable");

    // Fn+T: back to the cable, and the computer sets the keyboard up again.
    b.press(FN);
    b.press(T);
    b.release(T);
    b.release(FN);
    b.emu.run_ms(3000);
    b.ok();
    assert_eq!(b.emu.link_mode(), 0);
    assert!(b.emu.host.idle());
    assert_eq!(b.emu.peek(0x12E0), 1);
    b.drain();
    b.press(A);
    assert_eq!(b.reports(1), [boot_report(0, &[4])]);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn every_effect_runs() {
    let b = board();
    let mut l = b.live();
    for mode in 0..20 {
        let state = RgbState {
            mode,
            rainbow: mode % 2 == 1,
            ..DEFAULT_RGB_STATE
        };
        l.device.set_rgb_state(&state).unwrap();
        // Some effects only light up around pressed keys.
        l.tap(A, 1, 20);
        let mut lit = false;
        for _ in 0..20 {
            l.run(100);
            lit |= l.lights().iter().any(|(_, c)| *c != [0; 3]);
        }
        assert_eq!(lit, mode != MODE_OFF, "effect {mode}");
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_minute_of_random_keys() {
    let mut b = board();
    let start = b.emu.millis();
    let mut seed = 0x1234_5678_u32;
    let mut random = |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    let mut held: Vec<usize> = Vec::new();
    while b.emu.millis() - start < 60_000 {
        if held.len() > 4 || (!held.is_empty() && random(2) == 0) {
            let i = random(held.len() as u32) as usize;
            b.emu.key(held.swap_remove(i), false);
        } else {
            let slot = random(126) as usize;
            held.push(slot);
            b.emu.key(slot, true);
        }
        b.emu.run_ms(u64::from(10 + random(150)));
        b.ok();
    }
    b.emu.release_all();
    b.emu.run_ms(100);
    b.ok();
}
