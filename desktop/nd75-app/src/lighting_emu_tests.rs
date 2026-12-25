//! What the Lighting tab writes, compared with what the lights of the emulated
//! keyboard then show and with the tab's preview. Needs `ND75_FIRMWARE`.
use crate::fw_preview::FwPreview;
use crate::screen::emu_tests::Keyboard;
use nd75_protocol::perkey::LED_SLOTS;
use nd75_protocol::rgb::{Color, RgbState, MODE_PER_KEY};
use std::time::{Duration, Instant};

/// Mean of each channel and the share of lit keys, over keys and time.
fn look(mut sample: impl FnMut(usize) -> [u8; 3]) -> [f32; 4] {
    let mut sum = [0.0; 4];
    let mut n = 0.0;
    for &slot in LED_SLOTS.iter() {
        let c = sample(slot);
        for i in 0..3 {
            sum[i] += f32::from(c[i]);
        }
        sum[3] += f32::from(u8::from(c != [0; 3])) * 100.0;
        n += 1.0;
    }
    sum.map(|v| v / n)
}

fn compare(k: &Keyboard, s: RgbState) -> ([f32; 4], [f32; 4]) {
    k.device().set_rgb_state(&s).expect("write");
    // The boot and write animations end first.
    std::thread::sleep(Duration::from_millis(1500));
    let mut preview = FwPreview::new();
    let began = Instant::now();
    let mut t = 0.0;
    while t < 1.5 {
        t += 0.016;
        preview.step(&s, t);
    }
    let (mut real, mut shown) = ([0.0; 4], [0.0; 4]);
    let samples = 60;
    for _ in 0..samples {
        std::thread::sleep(Duration::from_millis(50));
        let now = 1.5 + began.elapsed().as_secs_f64();
        while t < now {
            t += 0.016;
            preview.step(&s, t);
        }
        let e = k.emu.lock();
        let a = look(|slot| e.light(slot));
        drop(e);
        let b = look(|slot| {
            preview.glow(slot).map_or([0; 3], |(c, f)| {
                c.map(|v| (f32::from(v) * f * 253.0 / 255.0).round() as u8)
            })
        });
        for i in 0..4 {
            real[i] += a[i] / samples as f32;
            shown[i] += b[i] / samples as f32;
        }
    }
    (real, shown)
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_lights_show_what_the_preview_does() {
    let k = Keyboard::new();
    let mut off = Vec::new();
    let base = RgbState {
        mode: 0,
        color: Color {
            r: 255,
            g: 96,
            b: 0,
        },
        rainbow: false,
        brightness: 5,
        speed: 3,
        direction: 0,
    };
    let mut cases = Vec::new();
    for brightness in 1..=5 {
        cases.push(RgbState { brightness, ..base });
    }
    for mode in 1..=19 {
        cases.push(RgbState { mode, ..base });
    }
    for mode in [3, 4, 6, 8, 9, 10, 11] {
        cases.push(RgbState {
            mode,
            rainbow: true,
            direction: 1,
            speed: 5,
            ..base
        });
    }
    for s in cases {
        let (real, shown) = compare(&k, s);
        // Animations don't run in step, and some pick at random.
        let close = (0..4).all(|i| (real[i] - shown[i]).abs() <= 6.0 + 0.3 * real[i].max(shown[i]));
        let line = format!(
            "mode {} bright {} speed {} dir {} rainbow {}: keyboard {real:.0?} preview {shown:.0?}",
            s.mode, s.brightness, s.speed, s.direction, s.rainbow
        );
        println!("{}{line}", if close { "" } else { "DIFFERS " });
        if !close {
            off.push(line);
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn painted_keys_show_their_own_colours() {
    let k = Keyboard::new();
    // A colour of its own for every key, some of them left off.
    let painted: Vec<(usize, Option<[u8; 3]>)> = LED_SLOTS
        .iter()
        .enumerate()
        .map(|(n, slot)| {
            let n = n as u8;
            let colour = [n * 3, 255 - n * 3, n % 7 * 40];
            (*slot, (!n.is_multiple_of(9)).then_some(colour))
        })
        .collect();
    let mut d = k.device();
    d.set_perkey(&painted).expect("keys");
    d.set_rgb_state(&RgbState {
        mode: MODE_PER_KEY,
        color: Color { r: 0, g: 0, b: 0 },
        rainbow: false,
        brightness: 5,
        speed: 3,
        direction: 0,
    })
    .expect("mode");
    std::thread::sleep(Duration::from_millis(1500));
    let e = k.emu.lock();
    // The lights run a little below full: 253 of 255.
    let at = |v: u8| (u16::from(v) * 253 / 255) as u8;
    let wrong: Vec<String> = painted
        .iter()
        .filter_map(|(slot, c)| {
            let want = c.map_or([0; 3], |c| c.map(at));
            let got = e.light(*slot);
            let close = (0..3).all(|i| got[i].abs_diff(want[i]) <= 2);
            (!close).then(|| format!("slot {slot}: {got:?}, painted {want:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
