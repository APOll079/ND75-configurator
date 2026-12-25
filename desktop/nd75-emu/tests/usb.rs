//! The USB cable with the real firmware: enumeration, unplugging, suspend and
//! faults. Needs `ND75_FIRMWARE`; run with `-- --include-ignored`.

use nd75_emu::{find_firmware, Emu, Emulator, Memory, UsbFault};
use nd75_protocol::commands::op;
use nd75_protocol::config::{time_sync_payload, ClockTime};
use nd75_protocol::keymap::{patch_slot, raw_layer_problems, stock_layer, Layer9};
use nd75_protocol::macros::{encode_macros, MacroStep, StepKind};
use nd75_protocol::packet::{command_packet, command_packet_param};
use nd75_protocol::perkey::{blank_perkey, patch_perkey};
use nd75_protocol::rgb::{RgbState, DEFAULT_RGB_STATE};
use nd75_protocol::settings_page::factory_settings_page;
use nd75_protocol::{Error, Layer, Nd75Device, Packet, Transport};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn firmware() -> Vec<u8> {
    let path = std::env::var_os("ND75_FIRMWARE").expect("ND75_FIRMWARE is not set");
    let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
    find_firmware(&file).expect("no V1.03 image in ND75_FIRMWARE")
}

fn started() -> Emu {
    let mut e = Emu::new(firmware());
    e.run_ms(3000);
    assert_eq!(e.stopped(), None);
    e
}

/// The slot of the key at a matrix position.
fn slot(column: usize, row: usize) -> usize {
    usize::from(firmware()[0x1462C + column * 8 + row])
}

/// A keyboard running no faster than a real one, as in the app.
struct Live {
    emu: Emulator,
    control: Box<dyn Transport>,
    screen: Box<dyn Transport>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Live {
    fn new() -> Self {
        let emu = Emulator::new(started());
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (emu, stop) = (emu.clone(), stop.clone());
            move || {
                let began = Instant::now();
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
        let (control, screen) = emu.open();
        Self {
            emu,
            control,
            screen,
            stop,
            thread: Some(thread),
        }
    }

    /// Another device on the same keyboard, as the app opens one.
    fn device(&self) -> Nd75Device {
        let (control, screen) = self.emu.open();
        let mut d = Nd75Device::new(control, Some(screen));
        assert_eq!(d.firmware_version().unwrap().version, "V13");
        d
    }

    fn until(&self, what: &str, f: impl Fn(&Emu) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f(&self.emu.lock()) {
            assert!(Instant::now() < end, "no {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Waits this long on the keyboard's clock, which a busy PC slows.
    fn rest(&self, ms: u64) {
        let end = self.emu.lock().millis() + ms;
        while self.emu.lock().millis() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn send(&mut self, p: &Packet) {
        self.control.send_feature(p).unwrap();
        self.rest(10);
    }

    fn get(&mut self) -> Packet {
        let p = self.control.receive_feature().unwrap();
        self.rest(10);
        p
    }

    /// Begin, write command and the reply to it.
    fn begin_keymap_write(&mut self) {
        self.send(&command_packet(op::BEGIN_TX));
        assert_eq!(self.get()[3], 1);
        self.send(&command_packet_param(op::WRITE_KEYMAP_L0, 9));
        assert_eq!(self.get()[3], 1);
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

fn io_error<T: std::fmt::Debug>(r: nd75_protocol::Result<T>, ending: &str) {
    match r {
        Err(Error::Io(m)) => assert!(m.ends_with(ending), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn enumeration() {
    let e = started();
    let i = e.usb_info().expect("not enumerated");
    assert_eq!(
        (i.vendor_id, i.product_id, i.release),
        (0x36B5, 0x2BA7, 0x0103)
    );
    assert_eq!(
        (i.manufacturer.as_str(), i.product.as_str()),
        ("SONiX", "ND75")
    );
    assert_eq!(e.usb_address(), 1);
    assert_eq!(i.device.len(), 18);
    assert_eq!(
        i.configuration.len(),
        usize::from(u16::from_le_bytes([i.configuration[2], i.configuration[3]]))
    );
    let interfaces: Vec<_> = i
        .interfaces
        .iter()
        .map(|f| {
            assert_eq!(f.class, 3);
            (f.number, &f.endpoints[..], f.report_descriptor.len())
        })
        .collect();
    assert_eq!(
        interfaces,
        [
            (0, &[0x81][..], 0x41),
            (1, &[0x82][..], 0x9E),
            (2, &[0x84, 0x03][..], 0x23),
            (3, &[0x86][..], 0x1E),
        ]
    );
    // The control interface is on the vendor page FF13, the screen on FF68.
    assert!(i.interfaces[3]
        .report_descriptor
        .starts_with(&[6, 0x13, 0xFF]));
    assert!(i.interfaces[2]
        .report_descriptor
        .starts_with(&[6, 0x68, 0xFF]));
    // Only the device qualifier is stalled.
    assert_eq!(i.stalled, [[0x80, 6, 0, 6, 0, 0, 10, 0]]);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_cable_out_and_in_again() {
    let mut e = started();
    let a = slot(1, 3);
    e.set_battery(80, true);
    let saved = e.memory();
    e.host.set_lights(2);
    e.run_ms(100);
    assert_eq!(e.peek(0x12EC), 2);
    e.unplug_cable();
    assert!(!e.cable_plugged());
    assert!(e.usb_info().is_none());
    e.run_ms(100);
    assert!(e.usb_suspended());
    e.host.reports.iter_mut().for_each(|r| r.clear());
    e.key(a, true);
    e.run_ms(100);
    e.key(a, false);
    e.run_ms(100);
    assert!(e.host.reports.iter().all(|r| r.is_empty()));
    // With nothing on the bus it goes to sleep, on battery.
    e.run_ms(40_000);
    assert!(e.asleep());
    assert_eq!(e.stopped(), None);
    assert!(e.millis() > 43_000);
    assert_eq!(e.memory(), saved);

    e.plug_cable();
    e.run_ms(1000);
    assert!(e.cable_plugged() && !e.usb_suspended() && !e.asleep());
    assert_eq!(e.usb_info().expect("not enumerated").product, "ND75");
    // The computer sets the lock lights again.
    assert_eq!(e.peek(0x12EC), 2);
    e.host.reports.iter_mut().for_each(|r| r.clear());
    e.key(a, true);
    e.run_ms(100);
    // A is usage 4, in the boot keyboard report.
    assert_eq!(e.host.reports[1][0], [0, 0, 4, 0, 0, 0, 0, 0]);
    e.key(a, false);
    // It stays awake.
    e.run_ms(40_000);
    assert!(!e.asleep());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_key_wakes_the_computer() {
    let mut e = started();
    let a = slot(1, 3);
    e.suspend_computer();
    e.run_ms(100);
    assert!(e.usb_suspended() && e.usb_info().is_some());
    e.run_ms(40_000);
    assert!(e.asleep() && e.usb_suspended());
    e.host.reports.iter_mut().for_each(|r| r.clear());
    e.key(a, true);
    e.run_ms(500);
    assert!(!e.usb_suspended(), "no remote wake-up");
    e.key(a, false);
    e.run_ms(200);
    assert_eq!(e.stopped(), None);
    assert!(!e.asleep());

    // And the computer can wake by itself.
    e.suspend_computer();
    e.run_ms(40_000);
    assert!(e.asleep());
    e.resume_computer();
    e.run_ms(200);
    assert!(!e.asleep() && !e.usb_suspended());
    e.host.reports.iter_mut().for_each(|r| r.clear());
    e.key(a, true);
    e.run_ms(100);
    assert!(!e.host.reports[1].is_empty());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn an_open_keyboard_loses_and_finds_the_cable() {
    let mut l = Live::new();
    let mut d = l.device();
    let base = d.read_keymap_raw(Layer::Base).unwrap();
    l.emu.lock().unplug_cable();
    io_error(
        l.control.send_feature(&command_packet(op::BEGIN_TX)),
        "No such device",
    );
    io_error(l.control.receive_feature(), "No such device");
    io_error(l.screen.send_output(&[0; 64]), "No such device");
    io_error(
        l.control.read_input(Duration::from_millis(10)),
        "No such device",
    );
    assert!(d.read_keymap_raw(Layer::Base).is_err());
    l.emu.lock().plug_cable();
    l.until("enumeration", |e| e.usb_info().is_some());
    assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), base);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn in_the_radio_mode_the_computer_sees_no_keyboard() {
    let l = Live::new();
    let (mut control, _) = l.emu.open();
    let keys = |down: bool, a: (usize, usize), b: (usize, usize)| {
        for (c, r) in [a, b] {
            l.emu.lock().key(slot(c, r), down);
            l.rest(80);
        }
    };
    // Fn+R: 2.4G.
    keys(true, (10, 5), (4, 2));
    keys(false, (4, 2), (10, 5));
    l.until("2.4G", |e| e.link_mode() == 2 && e.usb_info().is_none());
    io_error(
        control.send_feature(&command_packet(op::BEGIN_TX)),
        "No such device",
    );
    // Fn+T: the cable again.
    keys(true, (10, 5), (5, 2));
    keys(false, (5, 2), (10, 5));
    l.until("enumeration", |e| e.usb_info().is_some());
    control.send_feature(&command_packet(op::BEGIN_TX)).unwrap();
}

/// The base layer now and one to write that differs from it.
fn pages(d: &mut Nd75Device) -> (Layer9, Layer9) {
    let base = d.read_keymap_raw(Layer::Base).unwrap();
    // F13 on the A key.
    let target = patch_slot(&base, slot(1, 3), [2, 0, 0x68, 0]);
    assert_ne!(base, target);
    (base, target)
}

/// `n` short macros, as packets.
fn macros_of(n: usize) -> Vec<Packet> {
    let step = |down| MacroStep {
        kind: StepKind::Key,
        usage: 4,
        down,
        delay: 2,
    };
    encode_macros(&vec![vec![step(true), step(false)]; n]).unwrap()
}

fn clock() -> Packet {
    time_sync_payload(&ClockTime {
        year: 2026,
        month: 5,
        day: 6,
        hour: 12,
        minute: 30,
        second: 0,
        weekday: 3,
    })
}

/// Arms one fault, writes a keymap page through it and reads the page back.
fn write_with(fault: UsbFault) -> (Result<(), String>, Layer9, Layer9, Layer9) {
    let l = Live::new();
    let mut d = l.device();
    let (before, target) = pages(&mut d);
    l.emu.lock().arm_usb_fault(fault);
    let began = Instant::now();
    let r = d
        .write_keymap_raw(Layer::Base, &target)
        .map(|_| ())
        .map_err(|e| e.to_string());
    println!("{fault:?}: {r:?} after {:?}", began.elapsed());
    assert_eq!(l.emu.lock().usb_faults_pending(), 0, "never happened");
    // Out of any half-finished state before looking.
    l.rest(2500);
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    assert_eq!(l.emu.lock().stopped(), None);
    (r, before, target, after)
}

/// The write is reported done, and the page is what was written.
fn survives(fault: UsbFault) {
    let (r, _, target, after) = write_with(fault);
    assert_eq!(r, Ok(()), "{fault:?}");
    assert_eq!(after, target, "{fault:?}");
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn faults_before_the_write_starts_are_tried_again() {
    for f in [
        UsbFault::LoseCommand(op::BEGIN_TX),
        UsbFault::LoseCommand(op::WRITE_KEYMAP_L0),
        UsbFault::LoseReply(op::BEGIN_TX),
    ] {
        survives(f);
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_lost_data_packet_is_written_again() {
    survives(UsbFault::LoseData(0));
    survives(UsbFault::LoseData(8));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_slow_bus_is_put_up_with() {
    let slow = Duration::from_millis(800);
    survives(UsbFault::Slow(slow));
    survives(UsbFault::SlowData(4, slow));
}

/// The keyboard gives up on the write while the computer is still sending it
/// and refuses the END: the page is written again.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_bus_that_stops_for_longer_than_the_keyboard_waits() {
    survives(UsbFault::SlowData(4, Duration::from_millis(2500)));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_corrupted_packet_is_noticed_and_written_again() {
    survives(UsbFault::CorruptData(1));
}

/// The page is erased and the keyboard waits for data, but the app never
/// heard that it was.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_lost_reply_to_the_write_command_is_waited_out() {
    survives(UsbFault::LoseReply(op::WRITE_KEYMAP_L0));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_lost_reply_to_end_is_settled_by_reading_back() {
    survives(UsbFault::LoseReply(op::END));
}

/// Every try fails: the app says so, and says the page may be part written.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_write_that_never_gets_through_is_reported() {
    let l = Live::new();
    let mut d = l.device();
    let (_, target) = pages(&mut d);
    for _ in 0..3 {
        l.emu.lock().arm_usb_fault(UsbFault::LoseData(5));
    }
    match d.write_keymap_raw(Layer::Base, &target) {
        Err(Error::Unfinished(m)) => assert!(m.contains("write it again"), "{m}"),
        other => panic!("{other:?}"),
    }
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    assert!(!raw_layer_problems(&after).is_empty(), "no sign of damage");
}

/// A half-written layer is seen as damaged, and stock keys replace it.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_damaged_layer_is_noticed_and_replaced_by_stock_keys() {
    let mut l = Live::new();
    l.begin_keymap_write();
    let mut first = [0; 64];
    first[4..8].copy_from_slice(&[2, 0, 0x68, 0]);
    l.send(&first);
    l.rest(2500);
    let mut d = l.device();
    let damaged = d.read_keymap_raw(Layer::Base).unwrap();
    assert!(!raw_layer_problems(&damaged).is_empty());
    d.write_keymap_raw(Layer::Base, &stock_layer()).unwrap();
    assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), stock_layer());
    // And the keys do what a new keyboard does.
    for (key, usage) in [((1, 3), 0x04), ((1, 2), 0x14)] {
        l.emu.lock().host.reports.iter_mut().for_each(|r| r.clear());
        l.emu.lock().key(slot(key.0, key.1), true);
        l.rest(150);
        assert_eq!(l.emu.lock().host.reports[1][0][2], usage);
        l.emu.lock().key(slot(key.0, key.1), false);
        l.rest(150);
    }
}

/// The app is started (or started again) while the keyboard still waits for
/// the rest of a write.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn connecting_during_an_unfinished_write_stores_one_packet_at_most() {
    let mut l = Live::new();
    l.begin_keymap_write();
    l.send(&[0; 64]);
    let mut d = l.device();
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    // The first packet sent was ours, the second the info command; no more.
    assert_eq!(after[2], [0xFF; 64]);
    assert!(!raw_layer_problems(&after).is_empty());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_read_after_a_refused_command_is_done_again() {
    let mut l = Live::new();
    let mut d = l.device();
    let base = d.read_keymap_raw(Layer::Base).unwrap();
    l.send(&command_packet(0x99));
    assert_eq!(l.get()[3], 0xFF);
    assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), base);
}

/// Macros, settings and lighting are read back too, and the clock needs its
/// END acknowledged.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn every_kind_of_write_survives_a_fault() {
    let l = Live::new();
    let mut d = l.device();
    let macros = macros_of(3);
    let step = |f: UsbFault| l.emu.lock().arm_usb_fault(f);
    for f in [
        UsbFault::LoseData(0),
        UsbFault::CorruptData(0),
        UsbFault::LoseReply(op::WRITE_MACROS),
        UsbFault::LoseReply(op::END),
    ] {
        step(f);
        d.write_macros(&macros).unwrap();
        assert_eq!(
            d.read_macros().unwrap()[..macros.len()],
            macros[..],
            "{f:?}"
        );
    }
    let mut brightness = 0;
    for f in [
        UsbFault::CorruptData(0),
        UsbFault::LoseReply(op::WRITE_RGB_STATE),
        UsbFault::SlowData(0, Duration::from_millis(2500)),
    ] {
        brightness += 1;
        let state = RgbState {
            brightness,
            ..DEFAULT_RGB_STATE
        };
        step(f);
        d.set_rgb_state(&state).unwrap();
        assert_eq!(d.read_rgb_state().unwrap(), state, "{f:?}");
    }
    for (preset, f) in [
        (3, UsbFault::CorruptData(0)),
        (4, UsbFault::LoseReply(op::WRITE_SETTINGS)),
    ] {
        step(f);
        assert_eq!(d.set_debounce(preset).unwrap(), preset);
        assert_eq!(d.debounce().unwrap(), preset);
    }
    for f in [
        UsbFault::LoseData(0),
        UsbFault::LoseReply(op::END),
        UsbFault::LoseReply(op::WRITE_CONFIG),
    ] {
        step(f);
        d.write_config(&clock()).unwrap();
        assert_eq!(l.emu.lock().time().hour, 12, "{f:?}");
    }
    assert_eq!(l.emu.lock().usb_faults_pending(), 0);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_cable_pulled_in_the_middle_of_a_write() {
    let l = Live::new();
    let mut d = l.device();
    let (_, target) = pages(&mut d);
    l.emu.lock().arm_usb_fault(UsbFault::CableOut(3));
    let began = Instant::now();
    let r = d.write_keymap_raw(Layer::Base, &target);
    println!("cable out: {r:?} after {:?}", began.elapsed());
    assert!(matches!(r, Err(Error::Unfinished(_))), "{r:?}");
    assert!(!l.emu.lock().cable_plugged());
    l.emu.lock().plug_cable();
    l.until("enumeration", |e| e.usb_info().is_some());
    // As the app does it: the new device is told of the cut-off write, so
    // nothing is sent while the keyboard still waits for the rest.
    let cut = d.unsettled();
    assert!(cut.is_some());
    let (control, screen) = l.emu.open();
    let mut d = Nd75Device::new(control, Some(screen));
    d.set_unsettled(cut);
    assert_eq!(d.firmware_version().unwrap().version, "V13");
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    println!(
        "page is target: {}, factory: {}",
        after == target,
        after == nd75_protocol::fake::default_base_layer()
    );
    assert_ne!(after, target);
    // Only what was sent before the cable went is there.
    assert_eq!(after[3], [0xFF; 64]);
    assert!(!raw_layer_problems(&after).is_empty());
    // What never arrived reads as erased flash, not as the factory keys.
    assert_eq!(after[8], [0xFF; 64]);
    // Without the last packet the keyboard ignores the page: A still types A.
    l.emu.lock().host.reports.iter_mut().for_each(|r| r.clear());
    l.emu.lock().key(slot(1, 3), true);
    l.rest(150);
    assert_eq!(l.emu.lock().host.reports[1][0], [0, 0, 4, 0, 0, 0, 0, 0]);
    l.emu.lock().key(slot(1, 3), false);
    d.write_keymap_raw(Layer::Base, &target).unwrap();
    assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), target);
}

// The firmware's own rules behind all this (nd75-protocol's fake.rs follows
// them too).

/// The nine packets of a page, with gaps after some of them; the reply to END.
fn page_with_gaps(gap: u64) -> Packet {
    let mut l = Live::new();
    l.begin_keymap_write();
    for i in 0..9u8 {
        let mut p = [0; 64];
        p[1] = i;
        l.send(&p);
        if i % 3 == 2 {
            l.rest(gap);
        }
    }
    l.send(&command_packet_param(op::END, 1));
    l.get()
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_keyboard_gives_up_after_two_quiet_seconds_and_refuses_end() {
    // Each packet starts the wait again.
    assert_eq!(page_with_gaps(1500)[3], 1);
    assert_eq!(page_with_gaps(2500)[3], 0xFF);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn after_a_lost_reply_the_next_command_is_stored_as_page_data() {
    let mut l = Live::new();
    let mut d = l.device();
    let (before, _) = pages(&mut d);
    l.send(&command_packet(op::BEGIN_TX));
    l.get();
    l.emu
        .lock()
        .arm_usb_fault(UsbFault::LoseReply(op::WRITE_KEYMAP_L0));
    l.send(&command_packet_param(op::WRITE_KEYMAP_L0, 9));
    io_error(l.control.receive_feature(), "Connection timed out");
    l.send(&command_packet(op::READ_BATTERY));
    l.rest(2500);
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    assert_ne!(after, before);
    assert_eq!(after[0][..2], [4, op::READ_BATTERY]);
    // The rest of the page was erased when the command arrived.
    assert_eq!(after[8], [0xFF; 64]);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn after_a_refused_command_the_next_read_loses_its_acknowledgement() {
    let mut l = Live::new();
    let mut read = |refused_first: bool| {
        if refused_first {
            l.send(&command_packet(0x99));
            assert_eq!(l.get()[3], 0xFF);
        }
        l.send(&command_packet(op::BEGIN_TX));
        assert_eq!(l.get()[3], 1);
        l.send(&command_packet_param(op::READ_KEYMAP_L0, 9));
        let first = l.get();
        l.rest(2500);
        first[..2] == [4, op::READ_KEYMAP_L0] && first[3] == 1
    };
    assert!(read(false));
    assert!(!read(true));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn replugged_within_two_seconds_it_is_still_taking_page_data() {
    let mut l = Live::new();
    l.begin_keymap_write();
    l.emu.lock().unplug_cable();
    l.rest(100);
    l.emu.lock().plug_cable();
    l.until("enumeration", |e| e.usb_info().is_some());
    l.send(&command_packet(op::BEGIN_TX));
    // Stored, not acknowledged.
    assert_eq!(l.get()[3], 0);
}

/// A small generator, so that a failure can be run again from its seed.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Keymap(Layer),
    PerKey,
    Macros,
    Rgb,
    Settings,
    Clock,
}

impl Kind {
    fn command(self) -> u8 {
        match self {
            Kind::Keymap(Layer::Base) => op::WRITE_KEYMAP_L0,
            Kind::Keymap(Layer::Fn) => op::WRITE_KEYMAP_L1,
            Kind::PerKey => op::WRITE_PERKEY,
            Kind::Macros => op::WRITE_MACROS,
            Kind::Rgb => op::WRITE_RGB_STATE,
            Kind::Settings => op::WRITE_SETTINGS,
            Kind::Clock => op::WRITE_CONFIG,
        }
    }

    fn packets(self) -> u64 {
        match self {
            Kind::Keymap(_) | Kind::PerKey => 9,
            Kind::Macros => 3,
            _ => 1,
        }
    }

    /// What the keyboard holds, as the app reads it. `None`: it can't make
    /// sense of it (or there is nothing to read back).
    fn read(self, d: &mut Nd75Device) -> Option<Vec<u8>> {
        let flat = |p: &[Packet]| p.concat();
        match self {
            Kind::Keymap(l) => Some(flat(&d.read_keymap_raw(l).unwrap())),
            Kind::PerKey => Some(flat(&d.read_perkey().unwrap())),
            Kind::Macros => Some(flat(&d.read_macros().unwrap()[..3])),
            Kind::Rgb => Some(d.read_raw(op::READ_RGB_STATE, 1).unwrap()[1].to_vec()),
            Kind::Settings => Some(d.read_settings_page().unwrap().to_vec()),
            Kind::Clock => None,
        }
    }

    /// New content, different for every `n`, and the write of it.
    fn write(self, d: &mut Nd75Device, n: u64) -> (Vec<u8>, nd75_protocol::Result<()>) {
        let byte = (n % 250) as u8 + 1;
        match self {
            Kind::Keymap(l) => {
                let mut page = stock_layer();
                for s in 1..40 {
                    page = patch_slot(&page, s, [2, 0, 4 + (byte % 26), 0]);
                }
                page = patch_slot(&page, 100, [2, 0, byte, 0]);
                (page.concat(), d.write_keymap_raw(l, &page).map(|_| ()))
            }
            Kind::PerKey => {
                let changes: Vec<_> = nd75_protocol::perkey::LED_SLOTS
                    .iter()
                    .map(|s| (*s, Some([byte, 2, 3])))
                    .collect();
                let page = patch_perkey(&blank_perkey(), &changes);
                (page.concat(), d.write_perkey(&page))
            }
            Kind::Macros => {
                let mut m = macros_of(8);
                m.resize(3, [0; 64]);
                m[2][60] = byte;
                (m.concat(), d.write_macros(&m))
            }
            Kind::Rgb => {
                let state = RgbState {
                    brightness: byte % 5,
                    speed: byte % 4,
                    color: nd75_protocol::rgb::Color {
                        r: byte,
                        g: 0,
                        b: 9,
                    },
                    ..DEFAULT_RGB_STATE
                };
                (
                    nd75_protocol::rgb::encode_rgb_state(&state).to_vec(),
                    d.set_rgb_state(&state),
                )
            }
            Kind::Settings => {
                let mut page = factory_settings_page();
                page[20] = byte;
                (page.to_vec(), d.write_settings_page(&page))
            }
            Kind::Clock => (Vec::new(), d.write_config(&clock())),
        }
    }
}

/// Hundreds of writes of every kind, each with one thing going wrong or none:
/// a transfer lost, spoilt or slow, the cable pulled, the power cut. What the
/// app is told is true, what is left is the old or the new content unless the
/// app says it may be neither, and writing again always repairs it.
///
/// `ND75_SOAK` sets the number of writes, `ND75_SEED` the sequence.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn soak() {
    let number = |name, or| std::env::var(name).map_or(or, |v| v.parse::<u64>().unwrap());
    let (writes, seed) = (number("ND75_SOAK", 30), number("ND75_SEED", 1));
    let l = Live::new();
    let mut d = l.device();
    let kinds = [
        Kind::Keymap(Layer::Base),
        Kind::Keymap(Layer::Fn),
        Kind::PerKey,
        Kind::Macros,
        Kind::Rgb,
        Kind::Settings,
        Kind::Clock,
    ];
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (mut ok, mut unconfirmed, mut refused) = (0, 0, 0);
    for n in 0..writes {
        let kind = kinds[rng.below(kinds.len() as u64) as usize];
        let old = kind.read(&mut d);
        let data = rng.below(kind.packets()) as usize;
        let slow = Duration::from_millis(2500);
        let fault = match rng.below(16) {
            0 => Some(UsbFault::LoseCommand(op::BEGIN_TX)),
            1 => Some(UsbFault::LoseCommand(kind.command())),
            2 => Some(UsbFault::LoseReply(kind.command())),
            3 => Some(UsbFault::LoseCommand(op::END)),
            4 => Some(UsbFault::LoseReply(op::END)),
            5 => Some(UsbFault::LoseData(data)),
            6 => Some(UsbFault::CorruptData(data)),
            7 => Some(UsbFault::CableOut(data)),
            8 => Some(UsbFault::SlowData(data, slow)),
            _ => None,
        };
        // A power cut somewhere in the erasing or programming.
        let cut = fault.is_none() && kind != Kind::Clock && rng.below(3) == 0;
        if let Some(f) = fault {
            l.emu.lock().arm_usb_fault(f);
        }
        if cut {
            let bytes = rng.below(2 * 1024 + kind.packets() * 64);
            l.emu
                .lock()
                .arm_power_cut(Memory::Processor, bytes as usize);
        }
        let cuts = l.emu.lock().power_cuts();
        let flash = l.emu.lock().writes();
        let (new, result) = kind.write(&mut d, n);
        let struck = l.emu.lock().power_cuts() > cuts;
        {
            let mut e = l.emu.lock();
            e.disarm_power_cut();
            e.clear_usb_faults();
        }
        // Without anything wrong it is written once: two erases and the 72
        // units of one page.
        if fault.is_none() && !struck && matches!(kind, Kind::Keymap(_)) {
            l.rest(100);
            let n_ops = l.emu.lock().writes() - flash;
            assert!(
                n_ops <= 74,
                "seed {seed}, write {n}: {n_ops} flash operations"
            );
        }
        // Back on the bus, as the app reconnects.
        let cable_out = !l.emu.lock().cable_plugged();
        if cable_out {
            l.emu.lock().plug_cable();
        }
        if cable_out || struck {
            l.until("enumeration", |e| e.usb_info().is_some());
            let cut_off = d.unsettled();
            let (control, screen) = l.emu.open();
            d = Nd75Device::new(control, Some(screen));
            d.set_unsettled(cut_off);
            d.firmware_version()
                .unwrap_or_else(|e| panic!("seed {seed}, write {n}: reconnect: {e}"));
        }
        let what = format!("seed {seed}, write {n}, {kind:?}, {fault:?}, cut {struck}: {result:?}");
        let held = kind.read(&mut d);
        match &result {
            Ok(()) => {
                ok += 1;
                if held.is_some() {
                    assert_eq!(held, Some(new.clone()), "{what}");
                }
            }
            Err(Error::Unfinished(_)) => {
                unconfirmed += 1;
                println!("not confirmed: {what}");
                // Old, new or part written; the way out is to write again.
                let (again, r) = kind.write(&mut d, n);
                assert!(r.is_ok(), "{what}; again: {r:?}");
                if let Some(held) = kind.read(&mut d) {
                    assert_eq!(held, again, "{what}");
                }
            }
            Err(_) => {
                refused += 1;
                // Then nothing was changed.
                assert_eq!(held, old, "{what}");
            }
        }
        assert_eq!(l.emu.lock().stopped(), None, "{what}");
    }
    println!("{writes} writes: {ok} done, {unconfirmed} not confirmed, {refused} not started");
}
