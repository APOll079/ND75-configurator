//! The USB cable with the real firmware: enumeration, unplugging, suspend and
//! faults. Needs `ND75_FIRMWARE`; run with `-- --include-ignored`.

use nd75_emu::{find_firmware, Emu, Emulator, UsbFault};
use nd75_protocol::commands::op;
use nd75_protocol::keymap::{patch_slot, Layer9};
use nd75_protocol::packet::{command_packet, command_packet_param};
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

/// Arms one fault, writes a keymap page through it and reads the page back.
fn write_with(fault: UsbFault) -> (Result<(), String>, Layer9, Layer9, Layer9) {
    let l = Live::new();
    let mut d = l.device();
    let (before, target) = pages(&mut d);
    l.emu.lock().arm_usb_fault(fault);
    let began = Instant::now();
    let r = d
        .write_keymap_raw(Layer::Base, &target)
        .map_err(|e| e.to_string());
    println!("{fault:?}: {r:?} after {:?}", began.elapsed());
    assert_eq!(l.emu.lock().usb_faults_pending(), 0, "never happened");
    // Out of any half-finished state before looking.
    l.rest(2500);
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    assert_eq!(l.emu.lock().stopped(), None);
    (r, before, target, after)
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn faults_before_the_write_starts_change_nothing() {
    for f in [
        UsbFault::LoseCommand(op::BEGIN_TX),
        UsbFault::LoseCommand(op::WRITE_KEYMAP_L0),
        UsbFault::LoseReply(op::BEGIN_TX),
    ] {
        let (r, before, _, after) = write_with(f);
        assert!(r.is_err(), "{f:?}");
        assert_eq!(after, before, "{f:?}");
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_lost_data_packet_is_written_again() {
    for f in [UsbFault::LoseData(0), UsbFault::LoseData(8)] {
        let (r, _, target, after) = write_with(f);
        assert_eq!(r, Ok(()), "{f:?}");
        assert_eq!(after, target, "{f:?}");
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_slow_bus_is_put_up_with() {
    let slow = Duration::from_millis(800);
    for f in [UsbFault::Slow(slow), UsbFault::SlowData(4, slow)] {
        let (r, _, target, after) = write_with(f);
        assert_eq!(r, Ok(()), "{f:?}");
        assert_eq!(after, target, "{f:?}");
    }
}

/// The keyboard gives up on the write while the computer is still sending it:
/// what Nd75Device reports and what is left.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_bus_that_stops_for_longer_than_the_keyboard_waits() {
    let (r, before, target, after) = write_with(UsbFault::SlowData(4, Duration::from_millis(2500)));
    println!(
        "result {r:?}; page is target: {}, unchanged: {}",
        after == target,
        after == before
    );
    // Nothing tells the computer: see the report on this.
    assert_eq!(r, Ok(()));
    assert_ne!(after, target);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_corrupted_packet_is_stored_and_not_noticed() {
    let (r, _, target, after) = write_with(UsbFault::CorruptData(1));
    assert_eq!(r, Ok(()));
    assert_ne!(after, target);
    assert_eq!(after[0], target[0]);
    assert_eq!(after[1][0], target[1][0] ^ 0xFF);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_lost_reply_to_the_write_command_leaves_the_page_erased() {
    let (r, before, target, after) = write_with(UsbFault::LoseReply(op::WRITE_KEYMAP_L0));
    assert!(r.is_err());
    assert_ne!(after, before);
    assert_ne!(after, target);
    assert_eq!(after[8], [0xFF; 64]);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_lost_reply_to_end_is_an_error_for_a_page_that_was_written() {
    let (r, _, target, after) = write_with(UsbFault::LoseReply(op::END));
    assert!(r.is_err());
    assert_eq!(after, target);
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
    assert!(r.is_err());
    assert!(!l.emu.lock().cable_plugged());
    l.emu.lock().plug_cable();
    l.until("enumeration", |e| e.usb_info().is_some());
    let mut d = l.device();
    l.rest(2500);
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    println!(
        "page is target: {}, factory: {}",
        after == target,
        after == nd75_protocol::fake::default_base_layer()
    );
    assert_ne!(after, target);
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

// What the firmware does that the pretend keyboard (nd75-protocol's fake.rs)
// does not: found with the faults above.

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
