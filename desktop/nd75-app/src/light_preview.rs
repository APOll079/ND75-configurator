//! Approximate preview of the 20 lighting effects on the drawn board.
//! Pure functions of (settings, key position, time) so they can be tested.

use nd75_protocol::rgb::{mode_uses_color, RgbState};
use std::f32::consts::TAU;

/// One key's position on the board: slot, and x/y as 0..1 across the board.
#[derive(Clone, Copy, Debug)]
pub struct KeyPos {
    pub slot: usize,
    pub x: f32,
    pub y: f32,
}

/// Backlight of one key: colour and strength 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub rgb: [u8; 3],
    pub level: f32,
}

pub(crate) fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9e37_79b1) ^ b.wrapping_mul(0x85eb_ca6b).wrapping_add(0x1234_5678);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65536.0
}

/// A soft pulse of half-width `w` around every whole number.
pub(crate) fn band(x: f32, w: f32) -> f32 {
    let f = x.rem_euclid(1.0);
    (1.0 - f.min(1.0 - f) / w).clamp(0.0, 1.0)
}

/// A trail behind a head moving along 0..1: 1 at the head, fading to 0.
pub(crate) fn trail(pos: f32, head: f32, len: f32) -> f32 {
    (1.0 - (head - pos).rem_euclid(1.0) / len).clamp(0.0, 1.0)
}

pub(crate) fn hsv(h: f32) -> [u8; 3] {
    eframe::egui::ecolor::Hsva::new(h.rem_euclid(1.0), 1.0, 1.0, 1.0).to_srgb()
}

/// Bounces 0 → 1 → 0.
fn bounce(x: f32) -> f32 {
    let f = x.rem_euclid(1.0);
    1.0 - (2.0 * f - 1.0).abs()
}

/// Speed setting (1..5) as cycles of the effect's base period per second.
pub(crate) fn rate(speed: u8) -> f32 {
    0.3 + 0.35 * speed.clamp(1, 5) as f32
}

/// Level (0..1) and a hue suggestion for rainbow, for one key at time `t`.
fn effect(s: &RgbState, k: &KeyPos, t: f32) -> (f32, f32) {
    let ph = t * rate(s.speed);
    let (x, y) = (k.x, k.y);
    let col = (x * 20.0) as u32;
    let sid = k.slot as u32;
    // Horizontal direction: Right = 1, Left = 0. Vertical: Down = 3, Up = 2.
    let dx = if s.direction == 1 { 1.0 } else { -1.0 };
    let dy = if s.direction == 3 { 1.0 } else { -1.0 };
    let (cx, cy) = ((x - 0.5) * 2.6, y - 0.5);
    let r = (cx * cx + cy * cy).sqrt() / 1.4;
    let h0 = x * 0.85;
    match s.mode {
        0 => (1.0, h0),
        1 | 2 => {
            let cycle = ph * 0.6 + hash(sid, 1) * 7.0;
            let n = cycle.floor() as u32;
            let on = if hash(sid, n.wrapping_add(11)) < 0.12 {
                1.0 - cycle.fract()
            } else {
                0.0
            };
            (if s.mode == 1 { on } else { 1.0 - on }, h0)
        }
        3 => {
            let cycle = ph * 0.8 + hash(sid, 2) * 9.0;
            let n = cycle.floor() as u32;
            let spark = if hash(sid, n.wrapping_add(31)) < 0.25 {
                (cycle.fract() * std::f32::consts::PI).sin()
            } else {
                0.0
            };
            (0.2 + 0.8 * spark, hash(sid, n))
        }
        4 => {
            let head = (ph * 0.5 + hash(col, 3)).rem_euclid(1.0);
            (trail(y, head, 0.4), h0)
        }
        5 => (1.0, x * 0.6 + ph * 0.15),
        6 => (0.5 + 0.5 * (TAU * ph * 0.4).sin(), h0),
        7 => (1.0, ph * 0.1),
        8 => (0.1 + 0.9 * band(r - ph * 0.4, 0.25), r),
        9 => (0.15 + 0.85 * band(y * 1.5 - dy * ph * 0.35, 0.3), y),
        10 => (0.5 + 0.5 * (TAU * (x * 1.5 - dx * ph * 0.4)).sin(), h0),
        11 => {
            let ang = cy.atan2(cx) / TAU + 0.5;
            (0.15 + 0.85 * band(ang - dx * ph * 0.3, 0.25), ang)
        }
        12 => {
            let f = (ph * 0.35).fract();
            let ring = (1.0 - (r - f * 1.2).abs() * 5.0).clamp(0.0, 1.0);
            (ring * (1.0 - f), r)
        }
        13 => {
            let head = (1.0 - (ph * 0.5 + hash(col, 4))).rem_euclid(1.0);
            (trail(1.0 - y, 1.0 - head, 0.4), h0)
        }
        14 => {
            let mut v = 0.0_f32;
            for i in 0..3u32 {
                let cycle = ph * 0.3 + i as f32 * 0.33;
                let n = cycle.floor() as u32;
                let f = cycle.fract();
                let (sx, sy) = (hash(n, i), hash(n, i + 9));
                let (ddx, ddy) = ((x - sx) * 2.6, y - sy);
                let d = (ddx * ddx + ddy * ddy).sqrt() / 2.0;
                v = v.max((1.0 - (d - f * 0.7).abs() * 8.0).clamp(0.0, 1.0) * (1.0 - f));
            }
            (v, x + y)
        }
        15 => (
            0.6 + 0.4 * (TAU * (x * 2.0 - dx * ph * 0.5)).sin(),
            h0 - dx * ph * 0.15,
        ),
        16 => (0.45 + 0.55 * (TAU * (ph * 0.4 - r * 0.6)).sin(), r),
        17 => (
            0.15 + 0.85 * band((x + y * 0.5) / 1.3 - dx * ph * 0.3, 0.2),
            h0,
        ),
        18 => (
            0.1 + 0.9 * (1.0 - (x - bounce(ph * 0.3)).abs() * 4.0).clamp(0.0, 1.0),
            x,
        ),
        _ => (0.0, 0.0),
    }
}

/// The glow of one key at time `t` seconds. `None` when the effect is Off.
pub fn glow(s: &RgbState, k: &KeyPos, t: f32) -> Glow {
    let (level, hue) = effect(s, k, t);
    let rgb = if s.rainbow || !mode_uses_color(s.mode) {
        hsv(hue)
    } else {
        [s.color.r, s.color.g, s.color.b]
    };
    Glow {
        rgb,
        level: level.clamp(0.0, 1.0),
    }
}

/// Key positions normalised to the board, from the layout.
pub fn positions(layout: &nd75_data::layout::LayoutDef) -> Vec<KeyPos> {
    let width = layout
        .keys
        .iter()
        .map(|k| (k.col + k.width) as f32)
        .fold(1.0_f32, f32::max);
    let rows = layout.keys.iter().map(|k| k.row).max().unwrap_or(1).max(1) as f32;
    let mut out: Vec<KeyPos> = layout
        .keys
        .iter()
        .map(|k| KeyPos {
            slot: k.slot,
            x: (k.col as f32 + k.width as f32 / 2.0) / width,
            y: k.row as f32 / rows,
        })
        .collect();
    // Keys with an LED but no keymap slot (the ISO `<`) glow too, under
    // their LED slot.
    for f in &layout.fixed_keys {
        if let Some(led) = f.led {
            out.push(KeyPos {
                slot: led,
                x: (f.col as f32 + f.width as f32 / 2.0) / width,
                y: f.row as f32 / rows,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_protocol::rgb::{Color, DEFAULT_RGB_STATE};

    fn keys() -> Vec<KeyPos> {
        (0..60)
            .map(|i| KeyPos {
                slot: i,
                x: (i % 15) as f32 / 14.0,
                y: (i / 15) as f32 / 3.0,
            })
            .collect()
    }

    #[test]
    fn levels_stay_in_range_for_every_effect() {
        for mode in 0..20u8 {
            for dir in [0, 1, 2, 3] {
                let s = RgbState {
                    mode,
                    direction: dir,
                    ..DEFAULT_RGB_STATE
                };
                for t in [0.0, 0.7, 5.3, 123.4] {
                    for k in keys() {
                        let g = glow(&s, &k, t);
                        assert!((0.0..=1.0).contains(&g.level), "mode {mode} t {t}");
                    }
                }
            }
        }
    }

    #[test]
    fn static_uses_the_chosen_colour() {
        let s = RgbState {
            mode: 0,
            color: Color { r: 1, g: 2, b: 3 },
            rainbow: false,
            ..DEFAULT_RGB_STATE
        };
        let g = glow(&s, &keys()[5], 1.0);
        assert_eq!(g.rgb, [1, 2, 3]);
        assert_eq!(g.level, 1.0);
    }

    #[test]
    fn rainbow_and_colourless_effects_ignore_the_colour() {
        let k = keys()[7];
        let s = RgbState {
            mode: 0,
            rainbow: true,
            ..DEFAULT_RGB_STATE
        };
        assert_ne!(glow(&s, &k, 0.0).rgb, [255, 0, 0]);
        let s = RgbState {
            mode: 7,
            ..DEFAULT_RGB_STATE
        };
        assert_ne!(glow(&s, &keys()[0], 1.0).rgb, glow(&s, &keys()[0], 5.0).rgb);
    }

    #[test]
    fn effects_move_over_time() {
        for mode in [1, 3, 4, 6, 8, 9, 10, 11, 12, 13, 15, 16, 17, 18] {
            let s = RgbState {
                mode,
                ..DEFAULT_RGB_STATE
            };
            let at = |t: f32| {
                keys()
                    .iter()
                    .map(|k| glow(&s, k, t).level)
                    .collect::<Vec<_>>()
            };
            assert_ne!(at(0.0), at(0.9), "mode {mode} is still");
        }
    }

    #[test]
    fn direction_flips_the_motion() {
        let k = keys()[3];
        let l = RgbState {
            mode: 10,
            direction: 0,
            ..DEFAULT_RGB_STATE
        };
        let r = RgbState { direction: 1, ..l };
        assert_ne!(glow(&l, &k, 1.0).level, glow(&r, &k, 1.0).level);
    }

    #[test]
    fn faster_speed_moves_further() {
        let k = keys()[3];
        let slow = RgbState {
            mode: 10,
            speed: 1,
            ..DEFAULT_RGB_STATE
        };
        let fast = RgbState { speed: 5, ..slow };
        assert_ne!(glow(&slow, &k, 1.0).level, glow(&fast, &k, 1.0).level);
    }

    #[test]
    fn off_is_dark() {
        let s = RgbState {
            mode: 19,
            ..DEFAULT_RGB_STATE
        };
        assert_eq!(glow(&s, &keys()[0], 1.0).level, 0.0);
    }
}

#[cfg(test)]
mod led_slots {
    use nd75_data::layout::{layout, Variant};
    use nd75_protocol::perkey::led_slot;

    #[test]
    fn every_key_of_both_layouts_has_a_led_slot() {
        for v in [Variant::Iso, Variant::Ansi] {
            for k in &layout(v).keys {
                assert!(
                    led_slot(k.slot).is_some(),
                    "{v:?} slot {} {}",
                    k.slot,
                    k.label
                );
            }
        }
    }
}
