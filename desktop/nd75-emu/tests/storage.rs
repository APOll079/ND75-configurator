//! Erases and writes take time, and the power can go meanwhile. Runs the real
//! firmware: `ND75_FIRMWARE=... cargo test --release --test storage -- --include-ignored`.

use nd75_emu::{find_firmware, Emu, Emulator, Memory};
use nd75_protocol::keymap::{encode_binding, patch_slot, Layer9};
use nd75_protocol::macros::{decode_macros, encode_macros, MacroStep, StepKind};
use nd75_protocol::tft::{rgba_to_rgb565, FRAME_BYTES};
use nd75_protocol::{KeyBinding, Layer, Nd75Device, Packet, Result, Transport};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The A key: column 1, row 3.
const A: usize = 8 + 3;
/// The base key map's page and length in it.
const KEYMAP: usize = 0x9400;
const PAGE: usize = 1024;
/// Where the pictures start on the chip.
const PICTURE: usize = 0x74_0000;

fn firmware() -> Vec<u8> {
    let path = std::env::var_os("ND75_FIRMWARE").expect("set ND75_FIRMWARE");
    let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
    find_firmware(&file).expect("no V1.03 image in ND75_FIRMWARE")
}

fn started(firmware: &[u8], saved: Option<&[u8]>) -> Emu {
    let mut e = Emu::new(firmware.to_vec());
    if let Some(s) = saved {
        assert!(e.restore(s));
    }
    e.run_ms(3000);
    assert_eq!(e.stopped(), None);
    e
}

/// A 1 KB page of the processor's flash out of saved memory, if it changed.
fn saved_page(saved: &[u8], at: usize) -> Option<&[u8]> {
    saved[8..]
        .chunks(5 + PAGE)
        .find(|r| r[0] == 0 && r[1..5] == ((at / PAGE) as u32).to_le_bytes())
        .map(|r| &r[5..])
}

/// What the thread that runs the keyboard saw.
#[derive(Default)]
struct Seen {
    /// Milliseconds at whose end a memory was busy.
    busy_ms: u64,
    /// The memory saved the first time it was busy.
    while_busy: Option<Vec<u8>>,
    /// The memory saved just after the first power cut.
    after_cut: Option<Vec<u8>>,
}

struct Live {
    emu: Emulator,
    device: Nd75Device,
    seen: Arc<Mutex<Seen>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn live(e: Emu) -> Live {
    let emu = Emulator::new(e);
    let (control, screen) = emu.open();
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(Seen::default()));
    let thread = std::thread::spawn({
        let (emu, stop, seen) = (emu.clone(), stop.clone(), seen.clone());
        move || {
            while !stop.load(Ordering::Relaxed) {
                {
                    let mut e = emu.lock();
                    e.run_ms(1);
                    let mut s = seen.lock().unwrap();
                    if e.busy() {
                        s.busy_ms += 1;
                        if s.while_busy.is_none() {
                            s.while_busy = Some(e.memory());
                        }
                    }
                    if e.power_cuts() > 0 && s.after_cut.is_none() {
                        s.after_cut = Some(e.memory());
                    }
                }
                std::thread::sleep(Duration::from_micros(100));
            }
        }
    });
    let mut device = Nd75Device::new(control, Some(screen));
    device.firmware_version().unwrap();
    Live {
        emu,
        device,
        seen,
        stop,
        thread: Some(thread),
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

impl Live {
    fn run(&self, ms: u64) {
        let mut e = self.emu.lock();
        e.run_ms(ms);
        assert_eq!(e.stopped(), None);
    }

    /// The first key report after pressing A.
    fn tap_a(&self, slot: usize) -> Option<Vec<u8>> {
        let mut e = self.emu.lock();
        e.host.reports[1].clear();
        e.key(slot, true);
        e.run_ms(60);
        e.key(slot, false);
        e.run_ms(60);
        e.host.reports[1].pop_front()
    }

    /// The base map with A changed to B.
    fn remapped(&mut self, slot: usize) -> Layer9 {
        let map = self.device.read_keymap_raw(Layer::Base).unwrap();
        patch_slot(&map, slot, encode_binding(&KeyBinding::key(5)))
    }
}

fn a_slot(firmware: &[u8]) -> usize {
    usize::from(firmware[0x1462C + A])
}

fn frame(n: u8) -> Vec<u8> {
    let rgba: Vec<u8> = (0..FRAME_BYTES * 2).map(|i| (i / 7) as u8 ^ n).collect();
    rgba_to_rgb565(&rgba)
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn writes_succeed_and_take_time() {
    let f = firmware();
    let slot = a_slot(&f);
    let mut l = live(started(&f, None));

    let map = l.remapped(slot);
    let before = l.seen.lock().unwrap().busy_ms;
    l.device.write_keymap_raw(Layer::Base, &map).unwrap();
    l.run(100);
    let busy = l.seen.lock().unwrap().busy_ms - before;
    println!("keymap write: processor flash busy {busy} ms");
    // Two page erases and one page of programming.
    assert!((55..=70).contains(&busy), "{busy}");
    assert_eq!(l.device.read_keymap_raw(Layer::Base).unwrap(), map);

    let step = |down| MacroStep {
        usage: 4,
        down,
        delay: 2,
        kind: StepKind::Key,
    };
    let macros = vec![vec![step(true), step(false)]];
    l.device
        .write_macros(&encode_macros(&macros).unwrap())
        .unwrap();
    assert_eq!(
        decode_macros(&l.device.read_macros().unwrap()).unwrap(),
        macros
    );
    assert_eq!(l.device.set_debounce(4).unwrap(), 4);

    let bytes = frame(0);
    let before = l.seen.lock().unwrap().busy_ms;
    let start = l.emu.lock().millis();
    l.device
        .upload_image(&bytes, &[100], &mut |_, _| {})
        .unwrap();
    let (busy, total) = (
        l.seen.lock().unwrap().busy_ms - before,
        l.emu.lock().millis() - start,
    );
    println!("one picture: chip and processor busy {busy} ms of {total} ms");
    // 16 sectors of 45 ms and 256 pages of 0.4 ms.
    assert!(busy >= 700, "{busy}");
    assert_eq!(
        l.emu.lock().flash_chip()[PICTURE + 0x100..][..FRAME_BYTES],
        bytes
    );
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_cut_in_a_key_map_write_is_repaired_by_writing_again() {
    let f = firmware();
    let slot = a_slot(&f);
    let mut l = live(started(&f, None));
    let map = l.remapped(slot);
    // The erase at the command, the erase before programming, 200 bytes.
    l.emu
        .lock()
        .arm_power_cut(Memory::Processor, 2 * PAGE + 200);
    // The app tries again by itself; what counts is the state at the cut.
    let _ = l.device.write_keymap_raw(Layer::Base, &map);
    l.run(100);
    assert_eq!(l.emu.lock().power_cuts(), 1);
    let cut = l.seen.lock().unwrap().after_cut.clone().unwrap();
    drop(l);

    let page = saved_page(&cut, KEYMAP).unwrap();
    let new: Vec<u8> = map.iter().flatten().copied().collect();
    assert_eq!(page[..200], new[..200]);
    assert!(page[200..].iter().all(|b| *b == 0xFF), "half a page");

    // It starts from its own firmware and takes the write again.
    let mut l = live(started(&f, Some(&cut)));
    l.device.write_keymap_raw(Layer::Base, &map).unwrap();
    l.run(100);
    assert_eq!(l.device.read_keymap_raw(Layer::Base).unwrap(), map);
    assert_eq!(l.tap_a(slot).unwrap()[2], 5);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_cut_leaves_an_erase_half_done() {
    let f = firmware();
    let slot = a_slot(&f);
    let mut l = live(started(&f, None));
    let map = l.remapped(slot);
    l.device.write_keymap_raw(Layer::Base, &map).unwrap();
    l.run(100);
    let whole = saved_page(&l.emu.lock().memory(), KEYMAP).unwrap().to_vec();
    l.emu.lock().arm_power_cut(Memory::Processor, 6);
    let _ = l.device.write_keymap_raw(Layer::Base, &map);
    let cut = l.seen.lock().unwrap().after_cut.clone().unwrap();
    let page = saved_page(&cut, KEYMAP).unwrap();
    assert!(page[..6].iter().all(|b| *b == 0xFF));
    assert_eq!(page[6..], whole[6..]);
    drop(l);
    started(&f, Some(&cut));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn power_off_while_busy_and_memory_saved_then() {
    let f = firmware();
    let slot = a_slot(&f);
    let mut l = live(started(&f, None));
    let map = l.remapped(slot);
    l.device.write_keymap_raw(Layer::Base, &map).unwrap();
    l.run(100);
    let saved = l.seen.lock().unwrap().while_busy.clone().unwrap();
    drop(l);
    // Saved in the middle of the first erase: the old state, and it works.
    assert_eq!(saved_page(&saved, KEYMAP), None);
    let mut e = started(&f, Some(&saved));

    // Cut at once, without arming: step until a write is under way.
    let green = nd75_protocol::rgb::RgbState {
        mode: 0,
        ..nd75_protocol::rgb::DEFAULT_RGB_STATE
    };
    let mut l = live(e);
    let emu = l.emu.clone();
    let writer = std::thread::spawn(move || {
        let _ = l.device.set_rgb_state(&green);
        l
    });
    loop {
        let mut g = emu.lock();
        if g.busy() {
            let writes = g.writes();
            g.power_cycle();
            assert!(!g.busy());
            assert_eq!(g.writes(), writes + 1);
            break;
        }
        drop(g);
        assert!(!writer.is_finished(), "the write never kept a memory busy");
        std::thread::sleep(Duration::from_micros(50));
    }
    let l = writer.join().unwrap();
    l.run(3000);
    let saved = l.emu.lock().memory();
    drop(l);
    e = started(&f, Some(&saved));
    assert_eq!(e.link_mode(), 0);
    e.run_ms(100);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_cut_in_a_picture_write() {
    let f = firmware();
    let mut l = live(started(&f, None));
    let bytes = frame(0);
    // The first sector erased, then 100 bytes of it.
    l.emu.lock().arm_power_cut(Memory::Pictures, 4096 + 100);
    let emu = l.emu.clone();
    let r = l
        .device
        .upload_image_cancel(&bytes, &[100], &mut |_, _| {}, &|| {
            emu.lock().power_cuts() > 0
        });
    assert!(r.is_err());
    let e = l.emu.lock();
    assert_eq!(e.power_cuts(), 1);
    let chip = &e.flash_chip()[PICTURE..];
    // The header and the start of the picture share the first page.
    assert_eq!((chip[0], chip[1]), (1, 100));
    assert!(chip[100..4096].iter().all(|b| *b == 0xFF));
    let saved = e.memory();
    drop(e);
    drop(l);

    let mut l = live(started(&f, Some(&saved)));
    l.device
        .upload_image(&bytes, &[100], &mut |_, _| {})
        .unwrap();
    assert_eq!(
        l.emu.lock().flash_chip()[PICTURE + 0x100..][..FRAME_BYTES],
        bytes
    );
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn memory_saved_by_the_old_8_mb_emulator_loads() {
    let f = firmware();
    // The format as it was: a tag, then changed 1 KB pages.
    let mut saved = b"ND75EMU1".to_vec();
    let mut page = [0xFF; PAGE];
    page[0x100] = 9;
    for at in [PICTURE, 0x7F_FC00] {
        saved.push(1);
        saved.extend(((at / PAGE) as u32).to_le_bytes());
        saved.extend(page);
    }
    let e = started(&f, Some(&saved));
    assert_eq!(e.flash_chip().len(), 16 << 20);
    assert_eq!(e.flash_chip()[PICTURE + 0x100], 9);
    assert_eq!(e.flash_chip()[0x7F_FD00], 9);
}

/// A screen interface that stops reporting after a few chunks.
struct Deaf(Box<dyn Transport>, usize);

impl Transport for Deaf {
    fn send_feature(&mut self, p: &Packet) -> Result<()> {
        self.0.send_feature(p)
    }
    fn receive_feature(&mut self) -> Result<Packet> {
        self.0.receive_feature()
    }
    fn send_output(&mut self, data: &[u8]) -> Result<()> {
        self.0.send_output(data)
    }
    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        if self.1 == 0 {
            std::thread::sleep(timeout);
            return Ok(None);
        }
        let got = self.0.read_input(timeout)?;
        self.1 -= usize::from(got.is_some());
        Ok(got)
    }
}

/// The app gives up on a picture when something else is asked for. What comes
/// next must not be lost on a keyboard still waiting for the rest.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_write_right_after_a_cancelled_picture() {
    let f = firmware();
    let slot = a_slot(&f);
    let mut l = live(started(&f, None));
    let map = l.remapped(slot);
    let bytes = frame(0);
    let (control, screen) = l.emu.open();
    let mut d = Nd75Device::new(control, Some(Box::new(Deaf(screen, 5))));
    d.firmware_version().unwrap();
    let r = d.upload_image_cancel(&bytes, &[100], &mut |_, _| {}, &|| true);
    assert!(r.unwrap_err().to_string().contains("cancelled"));
    d.write_keymap_raw(Layer::Base, &map).unwrap();
    assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), map);
    l.device
        .upload_image(&bytes, &[100], &mut |_, _| {})
        .unwrap();
}
