//! The radio module and dongle against the real firmware. Run with
//! `ND75_FIRMWARE` set and `-- --include-ignored`.

use nd75_emu::{find_firmware, Conditions, Emu, Emulator, Status};
use nd75_protocol::dongle::{self, page_frames, reply_ok, Dongle};
use nd75_protocol::input::parse_report;
use nd75_protocol::keymap::{encode_binding, patch_slot, read_slot_bytes};
use nd75_protocol::macros::{decode_macros, encode_macros, MacroStep, StepKind};
use nd75_protocol::rgb::{RgbState, DEFAULT_RGB_STATE};
use nd75_protocol::settings_page::{
    factory_settings_page, sleep_preset, with_debounce, with_sleep,
};
use nd75_protocol::shadow::Shadow;
use nd75_protocol::{KeyBinding, Layer, Nd75Device, Transport};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Matrix positions (column, row).
type Key = (usize, usize);
const A: Key = (1, 3);
const F1: Key = (1, 0);
const Q: Key = (1, 2);
const W: Key = (2, 2);
const E: Key = (3, 2);
const R: Key = (4, 2);
const T: Key = (5, 2);
const FN: Key = (10, 5);
const TOP: [Key; 8] = [Q, W, E, R, T, (6, 2), (7, 2), (8, 2)];

/// Working memory: link-down `R[7]`, "link established" `R[0xF]`, the connection screen's sub-state, the computer's lock lights.
const LINK_DOWN: usize = 0xE3;
const ESTABLISHED: usize = 0xEB;
const UI_SUB: usize = 0x1E4;
const HOST_LEDS: usize = 0x12EC;
const PAIRING_SUB: u8 = 2;
const LINKING_SUB: u8 = 3;
const RESULT_SUB: u8 = 4;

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
    Board { emu, firmware }
}

fn slot(firmware: &[u8], (column, row): Key) -> usize {
    usize::from(firmware[0x1462C + column * 8 + row])
}

impl Board {
    fn key(&mut self, key: Key, down: bool) {
        self.emu.key(slot(&self.firmware, key), down);
        self.emu.run_ms(60);
        assert_eq!(self.emu.stopped(), None);
    }

    fn tap(&mut self, key: Key) {
        self.key(key, true);
        self.key(key, false);
    }

    fn chord(&mut self, key: Key) {
        self.key(FN, true);
        self.tap(key);
        self.key(FN, false);
    }

    /// Switches mode and waits until the Linking screen has gone.
    fn mode(&mut self, key: Key) {
        self.chord(key);
        self.emu.run_ms(6000);
    }

    fn reports(&mut self, interface: usize) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| self.emu.take_radio_report(interface)).collect()
    }

    fn drain(&mut self) {
        for i in 0..3 {
            self.reports(i);
        }
        self.emu.host.reports.iter_mut().for_each(|r| r.clear());
    }

    /// Selects 2.4G and switches off and on: it starts in that mode.
    fn restart_in_2_4g(&mut self) {
        self.mode(R);
        self.emu.power_cycle();
    }

    /// Frames of one type since power-on, with their times in microseconds.
    fn frames(&self, t: u8) -> Vec<(u64, Vec<u8>)> {
        self.emu
            .radio_frame_times()
            .into_iter()
            .zip(self.emu.radio_frames().iter().cloned())
            .filter(|(_, f)| f[0] == t)
            .collect()
    }

    fn set(&mut self, f: impl FnOnce(&mut Conditions)) {
        let mut c = self.emu.radio_conditions();
        f(&mut c);
        self.emu.set_radio_conditions(c);
    }
}

fn boot(keys: &[u8]) -> Vec<u8> {
    let mut r = vec![0; 8];
    r[2..2 + keys.len()].copy_from_slice(keys);
    r
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn mode_keys_choose_the_slot() {
    let mut b = board();
    // What the module learns at boot.
    assert_eq!(b.emu.radio_name(), b"ND75");
    assert_eq!(b.emu.radio_status(), (None, Status::Off));
    for (key, code, slot) in [(Q, 0x31, 1), (W, 0x32, 2), (E, 0x33, 3), (R, 0x30, 0)] {
        b.chord(key);
        assert_eq!(b.emu.radio_status(), (Some(slot), Status::Connecting));
        assert_eq!(b.emu.peek(UI_SUB), LINKING_SUB);
        b.emu.run_ms(1200);
        assert_eq!(b.emu.radio_status(), (Some(slot), Status::Linked));
        assert_eq!(b.emu.peek(ESTABLISHED), 1);
        assert_eq!(b.frames(0xA6).last().unwrap().1[1], code);
        b.emu.run_ms(5000);
    }
    b.mode(T);
    assert_eq!(b.emu.radio_status(), (None, Status::Off));
    assert_eq!(b.emu.link_mode(), 0);
    // The module is told the battery percent at the 30 s gauge poll.
    b.emu.set_battery(78, false);
    b.restart_in_2_4g();
    b.emu.run_ms(31_000);
    assert_eq!(b.emu.radio_battery(), Some(78));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn keys_arrive_over_the_radio() {
    let mut b = board();
    for mode in [R, Q] {
        b.mode(mode);
        b.drain();
        b.tap(A);
        assert_eq!(b.reports(0), [boot(&[4]), boot(&[])]);
        assert!(b.emu.host.reports[1].is_empty(), "nothing over the cable");

        // Eight keys: five in the boot report, the rest in the bitmap.
        for k in TOP {
            b.key(k, true);
        }
        let first = b.reports(0).pop().unwrap();
        let bitmap = b.reports(1).pop().unwrap();
        assert_eq!((bitmap.len(), bitmap[0]), (16, 1));
        let mut held = parse_report(&first).unwrap();
        held.extend(parse_report(&bitmap).unwrap());
        assert_eq!(held.len(), 8, "{held:?}");
        for k in TOP {
            b.key(k, false);
        }
        b.drain();
        b.key(FN, true);
        b.tap(F1);
        b.key(FN, false);
        assert_eq!(b.reports(2), [vec![3, 0x83, 1], vec![3, 0, 0]]);
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_dongle_hears_that_the_keyboard_is_there() {
    let mut b = board();
    b.chord(R);
    b.emu.run_ms(900);
    b.drain();
    // About 1.5 s after link up (FIRMWARE_NOTES round 10c).
    let start = b.emu.millis();
    let report = loop {
        b.emu.run_ms(100);
        if let Some(r) = b.reports(2).pop() {
            break r;
        }
        assert!(b.emu.millis() - start < 4000, "no report");
    };
    assert_eq!(report, [5, 0xA6, 0xFF, 1]);
    let after = b.emu.millis() - start;
    assert!((900..2200).contains(&after), "{after} ms");
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn frames_are_sent_again_when_the_ack_is_late_or_missing() {
    let mut b = board();
    b.mode(R);
    let press = |b: &mut Board| {
        let from = b.frames(0xA1).len();
        b.drain();
        b.key(A, true);
        let sent: Vec<_> = b.frames(0xA1).split_off(from);
        let seen = b.reports(0).len();
        b.key(A, false);
        b.emu.run_ms(100);
        (sent, seen)
    };
    let (sent, seen) = press(&mut b);
    assert_eq!((sent.len(), seen), (1, 1));

    // Later than the 6 ms the MCU waits, but in time to stop the third.
    b.set(|c| c.ack_delay_ms = 8);
    let (sent, seen) = press(&mut b);
    assert_eq!((sent.len(), seen), (2, 2), "{sent:?}");

    b.set(|c| c.ack_delay_ms = 100);
    let (sent, seen) = press(&mut b);
    assert_eq!((sent.len(), seen), (3, 3), "{sent:?}");
    for pair in sent.windows(2) {
        let gap = pair[1].0 - pair[0].0;
        assert!((5000..8000).contains(&gap), "{gap} us");
    }

    b.set(|c| {
        c.ack_delay_ms = 0;
        c.silent = true;
    });
    let (sent, seen) = press(&mut b);
    assert_eq!((sent.len(), seen), (3, 0), "{sent:?}");
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_lost_link_comes_back() {
    let mut b = board();
    b.mode(R);
    b.emu.set_radio_lights(2);
    b.emu.run_ms(50);
    assert_eq!(b.emu.peek(HOST_LEDS), 2);

    b.set(|c| c.out_of_range = true);
    b.emu.run_ms(100);
    assert_eq!(b.emu.radio_status(), (Some(0), Status::Lost));
    assert_eq!(
        [LINK_DOWN, ESTABLISHED, HOST_LEDS].map(|a| b.emu.peek(a)),
        [1, 0, 0]
    );
    b.drain();
    b.tap(A);
    // The keyboard asks to reconnect, and what it then sends goes nowhere.
    assert!(b.frames(0xA6).iter().any(|f| f.1[1] == 0));
    assert!(b.reports(0).is_empty());

    b.set(|c| c.out_of_range = false);
    b.emu.run_ms(700);
    assert_eq!(b.emu.radio_status(), (Some(0), Status::Linked));
    assert_eq!([ESTABLISHED, HOST_LEDS].map(|a| b.emu.peek(a)), [1, 2]);
    b.drain();
    b.tap(A);
    assert_eq!(b.reports(0), [boot(&[4]), boot(&[])]);

    // The same for a computer that is off, and for a dongle that is out.
    let off: [fn(&mut Conditions, bool); 2] =
        [|c, v| c.host_off = v, |c, v| c.dongle_unplugged = v];
    for set in off {
        b.set(|c| set(c, true));
        b.emu.run_ms(100);
        assert_eq!(b.emu.radio_status().1, Status::Lost);
        b.set(|c| set(c, false));
        b.emu.run_ms(700);
        assert_eq!(b.emu.radio_status().1, Status::Linked);
    }
    // Bluetooth doesn't care about the dongle.
    b.mode(W);
    b.set(|c| c.dongle_unplugged = true);
    b.emu.run_ms(100);
    assert_eq!(b.emu.radio_status(), (Some(2), Status::Linked));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_link_that_never_comes_fails_at_9_s() {
    let mut b = board();
    b.set(|c| c.never_links = true);
    b.chord(R);
    let from = b.emu.millis();
    assert_eq!(b.emu.peek(UI_SUB), LINKING_SUB);
    while b.emu.peek(UI_SUB) != RESULT_SUB {
        b.emu.run_ms(20);
        assert!(b.emu.millis() - from < 12_000, "no fail screen");
    }
    // 9 s from the key press, which was about 180 ms before `from`.
    let failed = b.emu.millis() - from;
    assert!((8400..9200).contains(&failed), "{failed} ms");
    assert_eq!(b.emu.peek(ESTABLISHED), 0);
    // The screens restart the idle countdown: asleep about 10 s after the
    // chooser is back, not 10 s after the key.
    b.emu.run_ms(10_000);
    assert!(!b.emu.asleep());
    b.emu.run_ms(5_000);
    assert!(b.emu.asleep());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn without_a_link_it_sleeps_10_s_after_the_last_key() {
    let mut b = board();
    b.set(|c| c.never_links = true);
    b.restart_in_2_4g();
    b.emu.run_ms(4000);
    b.tap(A);
    b.emu.run_ms(9500);
    assert!(!b.emu.asleep());
    b.emu.run_ms(1000);
    assert!(b.emu.asleep());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_slot_without_a_host_has_to_be_paired() {
    let mut b = board();
    b.emu.set_radio_paired(2, false);
    b.chord(W);
    b.emu.run_ms(2000);
    assert_eq!(b.emu.radio_status(), (Some(2), Status::Connecting));
    b.emu.run_ms(9000);

    let hold = |b: &mut Board| {
        b.key(FN, true);
        b.key(W, true);
        b.emu.run_ms(3500);
        b.key(W, false);
        b.key(FN, false);
    };
    hold(&mut b);
    assert!(b.frames(0xA6).iter().any(|f| f.1[1] == 0x51));
    assert_eq!(b.emu.radio_status(), (Some(2), Status::Pairing));
    assert_eq!(b.emu.peek(UI_SUB), PAIRING_SUB);
    b.emu.run_ms(3500);
    assert_eq!(b.emu.radio_status(), (Some(2), Status::Linked));
    assert!(b.emu.radio_paired(2));
    assert_eq!(b.emu.peek(ESTABLISHED), 1);

    // Remembered when the keyboard was off.
    b.emu.set_radio_paired(3, false);
    b.emu.power_cycle();
    b.emu.run_ms(5000);
    assert!(b.emu.radio_paired(2) && !b.emu.radio_paired(3));
    assert_eq!(b.emu.radio_status(), (Some(2), Status::Linked));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_refused_pairing_times_out() {
    let mut b = board();
    b.emu.set_radio_paired(2, false);
    b.set(|c| c.refuse_pairing = true);
    b.key(FN, true);
    b.key(W, true);
    b.emu.run_ms(3500);
    b.key(W, false);
    b.key(FN, false);
    b.emu.run_ms(20_000);
    assert_eq!(b.emu.radio_status(), (Some(2), Status::Pairing));
    assert_eq!(b.emu.peek(UI_SUB), PAIRING_SUB);
    assert!(!b.emu.asleep());
    // The screen gives up after 60 s.
    b.emu.run_ms(42_000);
    assert_ne!(b.emu.peek(UI_SUB), PAIRING_SUB);
    assert!(!b.emu.radio_paired(2));
}

/// The keyboard on its own thread.
struct Running {
    emu: Emulator,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    fn new(emu: Emu) -> Self {
        let emu = Emulator::new(emu);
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
        Self {
            emu,
            stop,
            thread: Some(thread),
        }
    }

    fn run(&self, ms: u64) {
        let mut e = self.emu.lock();
        e.run_ms(ms);
        assert_eq!(e.stopped(), None);
    }

    fn chord(&self, firmware: &[u8], key: Key) {
        for (k, down) in [(FN, true), (key, true), (key, false), (FN, false)] {
            self.emu.lock().key(slot(firmware, k), down);
            self.run(60);
        }
        self.run(4000);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The reply to a frame, matched as `dongle.rs` matches it.
fn ask(d: &mut dyn Transport, f: &[u8; 33], ms: u64) -> Option<Vec<u8>> {
    d.send_output(f).unwrap();
    let r = d.read_input(Duration::from_millis(ms)).unwrap()?;
    assert_eq!(r[..3], f[1..4]);
    Some(r)
}

/// `Dongle::write_page`, over the emulated dongle.
fn write_page(d: &mut dyn Transport, cmd: u8, data: &[u8]) {
    for f in page_frames(cmd, data) {
        let r = ask(d, &f, 2000).expect("no reply");
        // A write is answered with its header and a sum, not an echo.
        assert!(r[3..31].iter().all(|b| *b == 0), "{r:02x?}");
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_dongle_writes_keys_and_settings() {
    let b = board();
    let firmware = b.firmware.clone();
    let k = Running::new(b.emu);
    let (control, screen) = k.emu.open();
    let mut usb = Nd75Device::new(control, Some(screen));
    usb.firmware_version().unwrap();
    let a = slot(&firmware, A);
    let map = usb.read_keymap_raw(Layer::Base).unwrap();
    let map = patch_slot(&map, a, encode_binding(&KeyBinding::key(5)));
    let settings = usb.read_settings_page().unwrap();
    let settings = with_debounce(&with_sleep(&settings, 1).unwrap(), 4).unwrap();

    k.chord(&firmware, R);
    let mut d = k.emu.open_dongle();
    let info = ask(&mut *d, &dongle::frame(dongle::CMD_INFO, 0), 2000).unwrap();
    assert!(reply_ok(&info, dongle::CMD_INFO, 0));
    assert_eq!(info[3..11], [0x40, 0x30, 0, 0, 0xB5, 0x36, 0xA7, 0x2B]);
    k.emu.lock().set_battery(55, false);
    // The keyboard reads its gauge every 30 s.
    k.run(31_000);
    let battery = ask(&mut *d, &dongle::frame(dongle::CMD_BATTERY, 1), 2000).unwrap();
    assert!(reply_ok(&battery, dongle::CMD_BATTERY, 1));
    assert_eq!(battery[3], 55);

    let flat: Vec<u8> = map.iter().flatten().copied().collect();
    write_page(&mut *d, dongle::CMD_KEYMAP_BASE, &flat);
    write_page(&mut *d, dongle::CMD_SETTINGS, &settings[..28]);
    k.run(100);
    assert_eq!(k.emu.lock().peek(0x51), 4);
    k.emu.lock().take_radio_report(0);
    for down in [true, false] {
        k.emu.lock().key(a, down);
        k.run(60);
    }
    let mut keys = k.emu.open_dongle_input(0);
    let got = keys.read_input(Duration::from_secs(1)).unwrap();
    assert_eq!(got, Some(boot(&[5])));

    k.chord(&firmware, T);
    k.run(2000);
    let back = usb.read_keymap_raw(Layer::Base).unwrap();
    assert_eq!(
        read_slot_bytes(&back, a),
        encode_binding(&KeyBinding::key(5))
    );
    assert_eq!(back, map);
    assert_eq!(sleep_preset(&usb.read_settings_page().unwrap()), 1);
    // Over the cable the dongle has no link: nothing comes back.
    assert_eq!(ask(&mut *d, &dongle::frame(dongle::CMD_INFO, 0), 200), None);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn lost_and_late_replies() {
    let b = board();
    let firmware = b.firmware.clone();
    let k = Running::new(b.emu);
    k.chord(&firmware, R);
    let mut d = k.emu.open_dongle();
    let info = dongle::frame(dongle::CMD_INFO, 0);
    let set = |c: Conditions| k.emu.lock().set_radio_conditions(c);

    // Which of 30 reads are answered depends only on the seed.
    let run = |seed| {
        set(Conditions {
            loss_percent: 30,
            seed,
            ..Default::default()
        });
        let mut got = Vec::new();
        for _ in 0..30 {
            let mut e = k.emu.lock();
            e.dongle_write(&info).unwrap();
            e.run_ms(50);
            got.push(e.dongle_read().is_some());
        }
        got
    };
    let first = run(1);
    let answered = first.iter().filter(|a| **a).count();
    assert!((5..25).contains(&answered), "{answered}");
    set(Conditions::default());
    assert_eq!(run(2).len(), 30);
    set(Conditions::default());
    assert_eq!(run(1), first);

    // A late reply turns up when the next frame of the same kind waits for
    // its own: `dongle.rs` takes it, and cannot tell.
    set(Conditions {
        reply_delay_ms: 3000,
        ..Default::default()
    });
    let rgb = page_frames(dongle::CMD_PERKEY, &[0; 28])[0];
    assert_eq!(ask(&mut *d, &rgb, 100), None);
    k.run(3500);
    set(Conditions {
        silent: true,
        ..Default::default()
    });
    // This one never reaches the keyboard, yet it is "acknowledged".
    assert!(ask(&mut *d, &rgb, 100).is_some());

    set(Conditions {
        dongle_unplugged: true,
        ..Default::default()
    });
    assert!(d.send_output(&info).is_err());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_sleeping_keyboard_does_not_hear_the_dongle() {
    let mut b = board();
    b.restart_in_2_4g();
    b.emu.run_ms(5000);
    assert_eq!(b.emu.radio_status(), (Some(0), Status::Linked));
    // Without a link it sleeps after 10 s.
    b.set(|c| c.out_of_range = true);
    b.emu.run_ms(12_000);
    assert!(b.emu.asleep());
    b.set(|c| c.out_of_range = false);
    b.emu.run_ms(2000);
    assert!(b.emu.asleep(), "the module cannot wake it");
    let info = dongle::frame(dongle::CMD_INFO, 0);
    b.emu.dongle_write(&info).unwrap();
    b.emu.run_ms(100);
    assert!(b.emu.asleep());
    assert_eq!(b.emu.dongle_read(), None);
    b.drain();
    b.tap(A);
    assert!(!b.emu.asleep());
    b.emu.dongle_write(&info).unwrap();
    b.emu.run_ms(100);
    assert!(b.emu.dongle_read().is_some());
}

/// The app's own way over 2.4G: writes over the dongle, the reads of the
/// same pages from the copy saved over USB.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_apps_2_4g_device_writes_every_page() {
    let path = std::env::temp_dir().join(format!("nd75-emu-shadow-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let b = board();
    let firmware = b.firmware.clone();
    let k = Running::new(b.emu);
    let (control, screen) = k.emu.open();
    let mut usb = Nd75Device::new(control, Some(screen));
    usb.set_shadow(Shadow::load(path.clone()));
    usb.firmware_version().unwrap();
    let base = usb.read_keymap_raw(Layer::Base).unwrap();
    usb.read_settings_page().unwrap();

    k.chord(&firmware, R);
    let link = Dongle::over(k.emu.open_dongle());
    let mut air = Nd75Device::new_radio(link, Shadow::load(path.clone()));
    assert!(air.firmware_version().is_ok());
    assert!(air.radio_battery_percent().unwrap().is_some());
    let a = slot(&firmware, A);
    let map = patch_slot(&base, a, encode_binding(&KeyBinding::key(5)));
    air.write_keymap_raw(Layer::Base, &map).unwrap();
    let state = RgbState {
        brightness: 2,
        ..DEFAULT_RGB_STATE
    };
    air.set_rgb_state(&state).unwrap();
    let step = |down| MacroStep {
        kind: StepKind::Key,
        usage: 4,
        down,
        delay: 2,
    };
    let macros = encode_macros(&[vec![step(true), step(false)]]).unwrap();
    air.write_macros(&macros).unwrap();

    k.chord(&firmware, T);
    k.run(2000);
    assert_eq!(usb.read_keymap_raw(Layer::Base).unwrap(), map);
    assert_eq!(usb.read_rgb_state().unwrap().brightness, 2);
    let back = decode_macros(&usb.read_macros().unwrap()).unwrap();
    assert_eq!(back, decode_macros(&macros).unwrap());
    let _ = std::fs::remove_file(&path);
}

/// A small generator, so that a failure can be run again from its seed.
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// The first `len` bytes of the flash page at `at`, if it was ever written.
fn flash_page(emu: &Emulator, at: usize, len: usize) -> Option<Vec<u8>> {
    let saved = emu.lock().memory();
    saved[8..]
        .chunks(5 + 1024)
        .find(|r| r[0] == 0 && r[1..5] == ((at / 1024) as u32).to_le_bytes())
        .map(|r| r[5..5 + len].to_vec())
}

/// Replies that are lost, or late enough to turn up while a later frame waits
/// for its own. A write reported done is on the keyboard, whatever the
/// weather; one that isn't says so.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn lost_and_late_replies_never_pass_for_a_write() {
    let seeds: u64 = std::env::var("ND75_SOAK").map_or(16, |v| v.parse().unwrap());
    let b = board();
    let firmware = b.firmware.clone();
    let emu = Emulator::new(b.emu);
    // No faster than a real one, so that "late" means late to the app too.
    let stop = Arc::new(AtomicBool::new(false));
    let runner = std::thread::spawn({
        let (emu, stop) = (emu.clone(), stop.clone());
        move || {
            let began = std::time::Instant::now();
            let base = emu.lock().millis();
            while !stop.load(Ordering::Relaxed) {
                let due = base + began.elapsed().as_millis() as u64;
                {
                    let mut e = emu.lock();
                    let behind = due.saturating_sub(e.millis()).min(20);
                    e.run_ms(behind);
                }
                std::thread::sleep(Duration::from_micros(500));
            }
        }
    });
    let wait = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
    let chord = |key: Key| {
        for (k, down) in [(FN, true), (key, true), (key, false), (FN, false)] {
            emu.lock().key(slot(&firmware, k), down);
            wait(80);
        }
        wait(5000);
    };

    let (control, screen) = emu.open();
    let mut usb = Nd75Device::new(control, Some(screen));
    let dir = std::env::temp_dir().join(format!("nd75-emu-late-{}", std::process::id()));
    let path = dir.join("shadow.bin");
    let _ = std::fs::remove_file(&path);
    usb.set_shadow(Shadow::load(path.clone()));
    usb.firmware_version().unwrap();
    let base = usb.read_keymap_raw(Layer::Base).unwrap();
    chord(R);

    let mut air =
        Nd75Device::new_radio(Dongle::over(emu.open_dongle()), Shadow::load(path.clone()));
    air.firmware_version().unwrap();

    let (mut done, mut failed) = (0, 0);
    for seed in 1..=seeds {
        let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let loss = (next(&mut rng) % 4) as u8;
        let weather = Arc::new(AtomicBool::new(true));
        let changes = std::thread::spawn({
            let (emu, weather, mut rng) = (emu.clone(), weather.clone(), rng);
            move || {
                while weather.load(Ordering::Relaxed) {
                    let late = [0, 0, 0, 0, 500, 700, 1500][next(&mut rng) as usize % 7];
                    emu.lock().set_radio_conditions(Conditions {
                        reply_delay_ms: late,
                        loss_percent: loss,
                        seed,
                        ..Default::default()
                    });
                    std::thread::sleep(Duration::from_millis(30 + next(&mut rng) % 300));
                }
            }
        });
        let key = slot(&firmware, A);
        let value = [2, 0, 4 + (seed % 26) as u8, 0];
        let map = patch_slot(&base, key, value);
        let mut page = factory_settings_page();
        page[8] = 1 + (seed % 5) as u8;
        let keymap = seed % 3 != 0;
        let result = if keymap {
            air.write_keymap_raw(Layer::Base, &map).map(|_| ())
        } else {
            air.write_settings_page(&page)
        };
        weather.store(false, Ordering::Relaxed);
        changes.join().unwrap();
        emu.lock().set_radio_conditions(Conditions::default());
        wait(2000);
        let held = if keymap {
            flash_page(&emu, 0x9400, 576)
        } else {
            // A page like a new keyboard's isn't in what is saved.
            flash_page(&emu, 0x9000, 28).or_else(|| Some(factory_settings_page()[..28].to_vec()))
        };
        let wanted: Vec<u8> = if keymap {
            map.iter().flatten().copied().collect()
        } else {
            page[..28].to_vec()
        };
        match &result {
            Ok(()) => {
                done += 1;
                assert_eq!(held, Some(wanted), "seed {seed}: reported done");
            }
            Err(e) => {
                failed += 1;
                assert!(e.to_string().contains("write it again"), "seed {seed}: {e}");
                assert!(
                    air.doubtful(if keymap { 0x10 } else { 0x16 }),
                    "seed {seed}"
                );
                // Back in fair weather the same write goes through.
                if keymap {
                    air.write_keymap_raw(Layer::Base, &map).unwrap();
                    assert_eq!(flash_page(&emu, 0x9400, 576), Some(wanted), "seed {seed}");
                } else {
                    air.write_settings_page(&page).unwrap();
                }
            }
        }
    }
    println!("{done} written, {failed} reported as not confirmed");
    stop.store(true, Ordering::Relaxed);
    runner.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
