//! Battery, switches, lights and screen against the real firmware. Run with
//! `ND75_FIRMWARE` set and `-- --include-ignored`.

use nd75_emu::{find_firmware, Emu, Emulator};
use nd75_protocol::rgb::{Color, RgbState, DEFAULT_RGB_STATE};
use nd75_protocol::Nd75Device;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Matrix positions (column, row).
const A: (usize, usize) = (1, 3);
const R: (usize, usize) = (4, 2);
const FN: (usize, usize) = (10, 5);
const DEL: (usize, usize) = (13, 0);

fn firmware() -> Vec<u8> {
    let path = std::env::var_os("ND75_FIRMWARE").expect("ND75_FIRMWARE is not set");
    let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
    find_firmware(&file).expect("no V1.03 image in ND75_FIRMWARE")
}

fn booted() -> Emu {
    let mut e = Emu::new(firmware());
    e.run_ms(3000);
    assert_eq!(e.stopped(), None);
    e
}

fn slot(f: &[u8], (column, row): (usize, usize)) -> usize {
    usize::from(f[0x1462C + column * 8 + row])
}

/// Sends settings the way the app does, then hands the keyboard back.
fn configure(emu: Emu, f: impl FnOnce(&mut Nd75Device)) -> Emulator {
    let emu = Emulator::new(emu);
    let (control, screen) = emu.open();
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                emu.lock().run_ms(2);
                std::thread::sleep(Duration::from_micros(100));
            }
        });
        let mut device = Nd75Device::new(control, Some(screen));
        device.firmware_version().unwrap();
        f(&mut device);
        stop.store(true, Ordering::Relaxed);
    });
    emu
}

fn lit(e: &Emu) -> bool {
    (0..126).any(|s| e.light(s) != [0; 3])
}

/// Is usage 4 (the A key) in the last keyboard report? None without one.
fn has_a(report: &[u8]) -> bool {
    report[2..].contains(&4)
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_firmware_reads_the_gauge() {
    let mut e = booted();
    // The firmware's percent [0xED] and icon step [0xEC]; it polls every 30 s.
    assert_eq!((e.peek(0xED), e.peek(0xEC)), (80, 4));
    e.set_battery(37, false);
    e.run_ms(31_000);
    assert_eq!((e.peek(0xED), e.peek(0xEC)), (37, 2));
    assert_eq!(e.battery().percent, 37);
    let v = e.battery().volts;
    assert!((3.6..3.85).contains(&v), "{v}");
    // A gauge that does not answer reads as 0xFF (FIRMWARE_DECODE_5 2.4).
    e.set_gauge_missing(true);
    e.run_ms(31_000);
    assert_eq!((e.peek(0xED), e.stopped()), (0xFF, None));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn draining_and_charging() {
    let mut e = booted();
    e.run_ms(10_000);
    assert_eq!(e.battery().percent, 80, "drain is off by default");
    let with_lights = -e.battery().milliamps;
    e.set_battery_drain(true);
    e.set_battery_speed(3600.0);
    e.run_ms(3000);
    let low = e.battery().percent;
    assert!((60..80).contains(&low), "{low}, {with_lights} mA");
    e.set_battery_speed(1.0);
    e.run_ms(31_000);
    assert!(e.peek(0xED).abs_diff(e.battery().percent) <= 1);

    e.set_battery(low, true);
    e.run_ms(500);
    // Charging, not full: [0x55] and [0x56].
    assert_eq!((e.peek(0x55), e.peek(0x56)), (1, 0));
    assert!(e.battery().milliamps > 0.0);
    e.set_battery_speed(36_000.0);
    e.run_ms(3000);
    assert_eq!((e.battery().percent, e.battery().full), (100, true));
    assert_eq!((e.peek(0x55), e.peek(0x56)), (1, 1));
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn an_empty_battery_switches_it_off_until_the_cable_is_in() {
    let f = firmware();
    let a = slot(&f, A);
    let mut e = booted();
    assert!(lit(&e) && e.backlight());
    e.set_battery(1, false);
    e.set_battery_drain(true);
    e.set_battery_speed(36_000.0);
    e.run_ms(2000);
    assert!(e.powered_off());
    assert!(!lit(&e) && !e.backlight());
    assert!(e.screen().iter().all(|p| *p == 0));
    e.host.reports.iter_mut().for_each(|r| r.clear());
    e.key(a, true);
    e.run_ms(100);
    e.key(a, false);
    assert!(e.host.reports[1].is_empty());

    e.set_battery_speed(1.0);
    e.set_battery(0, true);
    e.run_ms(3000);
    assert_eq!((e.powered_off(), e.stopped()), (false, None));
    assert!(lit(&e) && e.backlight());
    e.host.reports[1].clear();
    e.key(a, true);
    e.run_ms(60);
    assert!(has_a(e.host.reports[1].back().unwrap()));
}

/// The first key report with A, in milliseconds after the press.
fn latency(e: &mut Emu, a: usize, phase_us: u64) -> f64 {
    e.run_us(phase_us);
    e.host.reports[1].clear();
    e.key(a, true);
    let mut us = 0;
    while !e.host.reports[1].iter().any(|r| has_a(r)) {
        e.run_us(100);
        us += 100;
        assert!(us < 100_000, "no report");
    }
    e.key(a, false);
    e.run_ms(80);
    us as f64 / 1000.0
}

/// Presses seen by the computer over `taps` taps of bouncing contacts.
fn presses(e: &mut Emu, a: usize, taps: usize) -> usize {
    e.host.reports[1].clear();
    for _ in 0..taps {
        for down in [true, false] {
            e.key(a, down);
            e.run_ms(80);
        }
    }
    let mut was = false;
    e.host.reports[1]
        .drain(..)
        .filter(|r| {
            let now = has_a(r);
            let new = now && !was;
            was = now;
            new
        })
        .count()
}

/// FIRMWARE_DECODE_3 6.2 and 6.3: presets 1 to 5 take a key after 2, 3, 7,
/// 10 and 14 scans; measured there at 3.1, 5.6, 15.2, 22.2 and 31.3 ms.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn each_debounce_preset_filters_and_delays() {
    let a = slot(&firmware(), A);
    let mut doubles = Vec::new();
    for (preset, want) in [(1, 3.1), (2, 5.6), (3, 15.2), (4, 22.2), (5, 31.3)] {
        let emu = configure(booted(), |d| {
            assert_eq!(d.set_debounce(preset).unwrap(), preset);
        });
        let mut e = emu.lock();
        e.run_ms(200);
        let mean = (0..20).map(|i| latency(&mut e, a, i * 370)).sum::<f64>() / 20.0;
        println!("preset {preset}: {mean:.1} ms from press to report");
        // The report waits up to 1 ms more for the computer to ask.
        assert!((want - 0.8..want + 1.8).contains(&mean), "{preset}: {mean}");
        assert_eq!(presses(&mut e, a, 40), 40, "clean contacts");
        e.set_bounce(12.0, 7);
        let n = presses(&mut e, a, 40);
        println!("preset {preset}: {n} presses from 40 taps with 12 ms of bounce");
        doubles.push(n as i64 - 40);
        assert_eq!(e.stopped(), None);
    }
    assert!(doubles[0] > 0 && doubles[1] > 0, "{doubles:?}");
    assert_eq!(doubles[2..], [0, 0, 0]);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn stuck_and_chattering_keys() {
    let a = slot(&firmware(), A);
    let mut e = booted();
    e.host.reports[1].clear();
    e.set_stuck(a, true);
    e.run_ms(60);
    e.key(a, true);
    e.run_ms(60);
    e.key(a, false);
    e.run_ms(60);
    assert_eq!(e.host.reports[1].len(), 1);
    assert!(has_a(&e.host.reports[1][0]), "held down");
    e.set_stuck(a, false);
    e.run_ms(60);
    assert!(!has_a(e.host.reports[1].back().unwrap()));

    e.set_chatter(a, true);
    e.host.reports[1].clear();
    e.key(a, true);
    e.run_ms(500);
    e.key(a, false);
    e.run_ms(60);
    let n = e.host.reports[1].iter().filter(|r| has_a(r)).count();
    assert!(n > 5, "one hold, {n} presses");
}

/// The lights come from the row pins and match registers. Static colours
/// must give exactly the vectors in docs/led_vectors.json.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn lights_at_the_pins_match_the_vectors() {
    let f = firmware();
    let json = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/led_vectors.json"
    ))
    .unwrap();
    // The vectors list the LEDs in the order of the firmware's table.
    let leds = &f[0x149BC..0x149BC + 83];
    let cases = [
        ("Static #1", [200, 60, 10], false, 5, 3),
        ("Static #2", [30, 200, 120], true, 3, 5),
        ("Static #3", [10, 120, 255], false, 1, 1),
    ];
    for (name, [r, g, b], rainbow, brightness, speed) in cases {
        let at = json.find(&format!("\"name\":\"{name}\"")).unwrap();
        let at = at + json[at..].find("\"post_frame\"").unwrap();
        let at = at + json[at..].find("\"pwm\":\"").unwrap() + 7;
        let want: Vec<u8> = (0..83 * 3)
            .map(|i| u8::from_str_radix(&json[at + 2 * i..at + 2 * i + 2], 16).unwrap())
            .collect();
        let state = RgbState {
            mode: 0,
            color: Color { r, g, b },
            rainbow,
            brightness,
            speed,
            direction: 0,
        };
        let emu = configure(booted(), |d| d.set_rgb_state(&state).unwrap());
        let mut e = emu.lock();
        e.run_ms(1500);
        let mut checked = 0;
        for s in 0..126 {
            let led = f[0x15120 + s];
            if let Some(n) = leds.iter().position(|l| *l == led) {
                assert_eq!(e.light(s), want[3 * n..3 * n + 3], "{name} LED {led}");
                checked += 1;
            }
        }
        assert!(checked >= 80, "{checked}");
    }
}

/// Over 2.4G with the shortest sleep time the keyboard sleeps after a minute.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn asleep_it_is_dark_and_draws_almost_nothing() {
    let f = firmware();
    let emu = configure(booted(), |d| {
        assert_eq!(d.set_sleep(1).unwrap(), 1);
        d.set_rgb_state(&DEFAULT_RGB_STATE).unwrap();
    });
    let mut e = emu.lock();
    let tap = |e: &mut Emu, k| {
        e.key(slot(&f, k), true);
        e.run_ms(60);
        e.key(slot(&f, k), false);
        e.run_ms(60);
    };
    e.key(slot(&f, FN), true);
    e.run_ms(60);
    tap(&mut e, R);
    e.key(slot(&f, FN), false);
    e.run_ms(8000);
    assert_eq!(e.link_mode(), 2);
    assert!(lit(&e) && e.backlight());
    let awake = -e.battery().milliamps;
    let mut waited = 0;
    while !e.asleep() || e.backlight() {
        e.run_ms(1000);
        waited += 1;
        assert!(waited < 200, "never slept");
    }
    e.run_ms(1000);
    assert!(!lit(&e));
    assert!(e.screen().iter().all(|p| *p == 0));
    let asleep = -e.battery().milliamps;
    assert!(awake > 30.0 && asleep < 1.0, "{awake} {asleep}");
    tap(&mut e, A);
    e.run_ms(2000);
    assert_eq!(e.stopped(), None);
    assert!(lit(&e) && e.backlight());
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn fn_del_turns_the_screen_off_and_on() {
    let f = firmware();
    let mut e = booted();
    let chord = |e: &mut Emu| {
        for (k, down) in [(FN, true), (DEL, true), (DEL, false), (FN, false)] {
            e.key(slot(&f, k), down);
            e.run_ms(60);
        }
        e.run_ms(500);
    };
    assert!(e.backlight() && e.screen().iter().any(|p| *p != 0));
    let generation = e.screen_generation();
    chord(&mut e);
    assert!(!e.backlight() && e.screen().iter().all(|p| *p == 0));
    assert!(e.screen_generation() > generation);
    chord(&mut e);
    assert!(e.backlight() && e.screen().iter().any(|p| *p != 0));
}
