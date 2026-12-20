//! Live lighting effects: pure frame generators. A frame is the colour of
//! every LED slot on the board at time `t`; nothing here touches USB.

use crate::light_preview::{hash, hsv, positions, rate, trail};
use nd75_data::layout::LayoutDef;
use nd75_protocol::perkey::led_slot;
use std::f32::consts::TAU;

/// One key on the board: its LED slot and place (x left to right, y top to
/// bottom, both 0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveKey {
    pub led: usize,
    pub x: f32,
    pub y: f32,
}

// Tables and timing of the driver's own "Colourful" and "Spectrum" modes,
// read from its UI library (`CustomLightMode`, see docs/FIRMWARE_NOTES.md,
// round 10b). Both are one colour for every key, stepped round a 192-entry
// wheel.

/// Colour wheel of "Colourful": one channel, 192 steps (library table at 0x100AF628).
const WHEEL: [u8; 192] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xF0, 0xE2, 0xD4, 0xC7, 0xBA, 0xAD, 0xA1, 0x95, 0x8A, 0x7E, 0x74, 0x6A, 0x60, 0x56, 0x4E,
    0x45, 0x3D, 0x35, 0x2E, 0x27, 0x21, 0x1C, 0x16, 0x12, 0x0D, 0x0A, 0x06, 0x04, 0x02, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x01, 0x02, 0x04, 0x06, 0x0A, 0x0D, 0x12, 0x16, 0x1C, 0x21, 0x27, 0x2E, 0x35, 0x3D, 0x45,
    0x4E, 0x56, 0x60, 0x6A, 0x74, 0x7E, 0x8A, 0x95, 0xA1, 0xAD, 0xBA, 0xC7, 0xD4, 0xE2, 0xF0, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
];

/// Same shape for "Spectrum" but topping out at 0x3F (library table at 0x100AF4A0).
const SPECTRUM_WHEEL: [u8; 192] = [
    0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F,
    0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F,
    0x3F, 0x3C, 0x38, 0x35, 0x32, 0x2E, 0x2B, 0x28, 0x26, 0x24, 0x22, 0x20, 0x1E, 0x1C, 0x1A, 0x18,
    0x16, 0x14, 0x12, 0x10, 0x0E, 0x0C, 0x0A, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x0A, 0x0C, 0x0E, 0x10, 0x12, 0x14, 0x16,
    0x18, 0x1A, 0x1C, 0x1E, 0x20, 0x22, 0x24, 0x26, 0x28, 0x2B, 0x2E, 0x32, 0x35, 0x38, 0x3C, 0x3F,
    0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F,
    0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F, 0x3F,
];

/// Library timer tick in seconds (the dialog timer is set to 16 ms).
const DRIVER_TICK: f32 = 0.016;

/// How many times the library has stepped its colours after `t` seconds. The
/// speed slider (1..15 in the library) sets a divider of `15 - speed` ticks,
/// at least 1. The app's 1..5 speeds map to 3, 6, 9, 12, 15 (not decoded).
fn driver_steps(speed: u8, t: f32) -> usize {
    let s = u32::from(speed.clamp(1, 5)) * 3;
    let divider = (15 - s).max(1);
    ((t / DRIVER_TICK) as u32 / divider) as usize
}

/// The three channels of a wheel at `step`: red at `step`, green a third of a
/// turn on, blue two thirds on.
fn wheel_rgb(table: &[u8; 192], step: usize) -> [u8; 3] {
    let c = step % 192;
    [table[c], table[(c + 64) % 192], table[(c + 128) % 192]]
}

/// One colour per LED slot.
pub type Frame = Vec<(usize, [u8; 3])>;

/// The board's keys that have an LED, from the layout's key positions.
pub fn live_keys(layout: &LayoutDef) -> Vec<LiveKey> {
    let mut out: Vec<LiveKey> = Vec::new();
    for k in positions(layout) {
        let Some(led) = led_slot(k.slot) else {
            continue;
        };
        if out.iter().all(|o| o.led != led) {
            out.push(LiveKey {
                led,
                x: k.x,
                y: k.y,
            });
        }
    }
    out
}

/// The driver's real-time effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fx {
    StaticOn,
    Starlight,
    Fluttering,
    DynamicBreathing,
    ColorfulFountain,
    RainbowWave,
    FollowingCurrents,
    PeakRevolving,
    /// Driver custom-light mode 6, decoded exactly.
    Colourful,
    /// Driver custom-light mode 8, decoded exactly.
    Spectrum,
    TurnOff,
}

impl Fx {
    pub const ALL: [Fx; 11] = [
        Fx::StaticOn,
        Fx::Starlight,
        Fx::Fluttering,
        Fx::DynamicBreathing,
        Fx::ColorfulFountain,
        Fx::RainbowWave,
        Fx::FollowingCurrents,
        Fx::PeakRevolving,
        Fx::Colourful,
        Fx::Spectrum,
        Fx::TurnOff,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Fx::StaticOn => "Static On",
            Fx::Starlight => "Starlight",
            Fx::Fluttering => "Fluttering",
            Fx::DynamicBreathing => "Dynamic Breathing",
            Fx::ColorfulFountain => "Colorful Fountain",
            Fx::RainbowWave => "Rainbow Wave",
            Fx::FollowingCurrents => "Following Currents",
            Fx::PeakRevolving => "Peak Revolving",
            Fx::Colourful => "Colourful",
            Fx::Spectrum => "Spectrum",
            Fx::TurnOff => "Turn Off",
        }
    }

    /// Whether the chosen colour is used (the rainbow effects ignore it).
    pub fn uses_colour(self) -> bool {
        !matches!(
            self,
            Fx::ColorfulFountain | Fx::RainbowWave | Fx::Colourful | Fx::Spectrum | Fx::TurnOff
        )
    }
}

/// `rgb` scaled by `level` (0..1).
pub fn scale(rgb: [u8; 3], level: f32) -> [u8; 3] {
    let l = level.clamp(0.0, 1.0);
    rgb.map(|c| (c as f32 * l).round() as u8)
}

/// Brightness setting 1..5 as a factor.
pub fn brightness_factor(b: u8) -> f32 {
    b.clamp(1, 5) as f32 / 5.0
}

/// Level 0..1 and colour for one key.
fn effect(fx: Fx, colour: [u8; 3], speed: u8, k: &LiveKey, t: f32) -> (f32, [u8; 3]) {
    let ph = t * rate(speed);
    let sid = k.led as u32;
    let (x, y) = (k.x, k.y);
    match fx {
        Fx::StaticOn => (1.0, colour),
        Fx::Starlight => {
            let cycle = ph * 0.6 + hash(sid, 1) * 7.0;
            let n = cycle.floor() as u32;
            let on = hash(sid, n.wrapping_add(11)) < 0.15;
            let f = cycle.fract();
            let level = if on {
                (f * std::f32::consts::PI).sin().powi(2)
            } else {
                0.0
            };
            (level, colour)
        }
        Fx::Fluttering => {
            let f = 0.15 + 0.35 * hash(sid, 2);
            let s = (TAU * (ph * f + hash(sid, 3))).sin() * 0.5 + 0.5;
            (s * s, colour)
        }
        Fx::DynamicBreathing => {
            let l = (1.0 - (TAU * ph * 0.25).cos()) / 2.0;
            (0.04 + 0.96 * l, colour)
        }
        Fx::ColorfulFountain => {
            let d = (((x - 0.5) * 1.6).powi(2) + (y - 1.0).powi(2)).sqrt() / 1.3;
            let head = (ph * 0.35).rem_euclid(1.0);
            (0.1 + 0.9 * trail(d, head, 0.5), hsv(d * 0.8 + ph * 0.2))
        }
        Fx::RainbowWave => (1.0, hsv(x * 0.85 - ph * 0.3)),
        Fx::FollowingCurrents => {
            let pos = x * 0.85 + y * 0.15;
            let head = (ph * 0.3).rem_euclid(1.0);
            (0.08 + 0.92 * trail(pos, head, 0.45), colour)
        }
        Fx::PeakRevolving => {
            let a = (y - 0.5).atan2((x - 0.5) * 0.5) / TAU + 0.5;
            let head = (ph * 0.3).rem_euclid(1.0);
            (0.05 + 0.95 * trail(a, head, 0.35), colour)
        }
        // The library scales by a key brightness of 0xFF (255/256).
        Fx::Colourful => (255.0 / 256.0, wheel_rgb(&WHEEL, driver_steps(speed, t))),
        Fx::Spectrum => (
            255.0 / 256.0,
            wheel_rgb(&SPECTRUM_WHEEL, driver_steps(speed, t)),
        ),
        Fx::TurnOff => (0.0, colour),
    }
}

/// The frame of effect `fx` at time `t` seconds. `speed` and `brightness`
/// are the 1..5 settings.
pub fn effect_frame(
    fx: Fx,
    colour: [u8; 3],
    speed: u8,
    brightness: u8,
    keys: &[LiveKey],
    t: f32,
) -> Frame {
    let b = brightness_factor(brightness);
    keys.iter()
        .map(|k| {
            let (l, c) = effect(fx, colour, speed, k, t);
            (k.led, scale(c, l * b))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> Vec<LiveKey> {
        (0..4)
            .flat_map(|r| {
                (0..5).map(move |c| LiveKey {
                    led: 1 + r * 5 + c,
                    x: c as f32 / 4.0,
                    y: r as f32 / 3.0,
                })
            })
            .collect()
    }

    const W: [u8; 3] = [255, 255, 255];

    #[test]
    fn static_on_is_the_colour_scaled_by_brightness() {
        let f = effect_frame(Fx::StaticOn, [200, 100, 0], 3, 5, &keys(), 1.0);
        assert_eq!(f.len(), 20);
        assert!(f.iter().all(|(_, c)| *c == [200, 100, 0]));
        let f = effect_frame(Fx::StaticOn, [200, 100, 0], 3, 1, &keys(), 1.0);
        assert!(f.iter().all(|(_, c)| *c == [40, 20, 0]));
    }

    #[test]
    fn turn_off_is_black() {
        let f = effect_frame(Fx::TurnOff, W, 3, 5, &keys(), 2.0);
        assert!(f.iter().all(|(_, c)| *c == [0; 3]));
    }

    #[test]
    fn breathing_swells_and_fades_together() {
        let ks = keys();
        let lo = effect_frame(Fx::DynamicBreathing, W, 3, 5, &ks, 0.0);
        assert!(lo.iter().all(|(_, c)| *c == [10, 10, 10]));
        // Half a breathing cycle later (cycle = 4 / rate(3) s).
        let half = 2.0 / rate(3);
        let hi = effect_frame(Fx::DynamicBreathing, W, 3, 5, &ks, half);
        assert!(hi.iter().all(|(_, c)| *c == [255, 255, 255]));
    }

    #[test]
    fn rainbow_wave_golden_values() {
        let ks = [
            LiveKey {
                led: 1,
                x: 0.0,
                y: 0.0,
            },
            LiveKey {
                led: 2,
                x: 0.5,
                y: 0.0,
            },
        ];
        let f = effect_frame(Fx::RainbowWave, W, 3, 5, &ks, 0.0);
        assert_eq!(f[0], (1, [255, 0, 0]));
        // hue 0.425: green falls, blue rises past the half way mark.
        let c = f[1].1;
        assert!(c[1] > 200 && c[0] < c[1], "{c:?}");
    }

    #[test]
    fn rainbow_wave_moves_with_time() {
        let ks = keys();
        let a = effect_frame(Fx::RainbowWave, W, 3, 5, &ks, 0.0);
        let b = effect_frame(Fx::RainbowWave, W, 3, 5, &ks, 0.7);
        assert_ne!(a, b);
    }

    #[test]
    fn driver_wheels_start_red_and_walk_the_wheel() {
        let ks = keys();
        // Step 0: red, scaled by the library's 255/256 (254) at brightness 5.
        let f = effect_frame(Fx::Colourful, W, 5, 5, &ks, 0.0);
        assert!(f.iter().all(|(_, c)| *c == [254, 0, 0]), "{:?}", f[0]);
        // Speed 5 steps every tick: 32 ticks in, blue has come up fully.
        let f = effect_frame(Fx::Colourful, W, 5, 5, &ks, 32.0 * DRIVER_TICK + 1e-4);
        assert_eq!(f[0].1, [254, 0, 254]);
        // Spectrum has the same hue order but tops out at 0x3F.
        let f = effect_frame(Fx::Spectrum, W, 5, 5, &ks, 0.0);
        assert_eq!(f[0].1, [63, 0, 0]);
        // Every key shows the same colour (no per-key phase in these modes).
        let f = effect_frame(Fx::Spectrum, W, 3, 5, &ks, 2.345);
        assert!(f.iter().all(|(_, c)| *c == f[0].1));
    }

    #[test]
    fn driver_steps_follow_the_divider() {
        // Speed 5 (library 15) and 4 (12 -> divider 3).
        assert_eq!(driver_steps(5, 0.0), 0);
        assert_eq!(driver_steps(5, 10.5 * DRIVER_TICK), 10);
        assert_eq!(driver_steps(4, 9.5 * DRIVER_TICK), 3);
        assert_eq!(driver_steps(1, 100.0 * DRIVER_TICK), 100 / 12);
    }

    #[test]
    fn frames_are_deterministic_and_stay_in_range() {
        let ks = keys();
        for fx in Fx::ALL {
            for t in [0.0, 0.37, 5.0, 123.4] {
                let a = effect_frame(fx, [10, 200, 30], 5, 3, &ks, t);
                assert_eq!(a, effect_frame(fx, [10, 200, 30], 5, 3, &ks, t), "{fx:?}");
                assert_eq!(a.len(), ks.len());
            }
        }
    }

    #[test]
    fn current_and_revolving_peaks_lit_somewhere_dark_elsewhere() {
        let ks = keys();
        for fx in [Fx::FollowingCurrents, Fx::PeakRevolving, Fx::Starlight] {
            let mut max = 0u8;
            let mut min = 255u8;
            for i in 0..40 {
                for (_, c) in effect_frame(fx, W, 3, 5, &ks, i as f32 * 0.25) {
                    max = max.max(c[0]);
                    min = min.min(c[0]);
                }
            }
            assert!(max > 200 && min < 40, "{fx:?} {min} {max}");
        }
    }

    #[test]
    fn live_keys_cover_the_iso_board_with_unique_led_slots() {
        let l = nd75_data::layout::layout(nd75_data::layout::Variant::Iso);
        let ks = live_keys(&l);
        let mut leds: Vec<_> = ks.iter().map(|k| k.led).collect();
        leds.sort();
        leds.dedup();
        assert_eq!(leds.len(), ks.len());
        assert!(ks.len() > 70);
        assert!(ks.iter().all(|k| nd75_protocol::perkey::has_led(k.led)));
    }
}
