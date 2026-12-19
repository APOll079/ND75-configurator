//! Helpers for the Per key editor: quick selections and gradients.

use nd75_data::layout::{LayoutDef, PhysicalKey};
use nd75_protocol::perkey::led_slot;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quick {
    Letters,
    FRow,
    Numbers,
    Arrows,
    Modifiers,
    Other,
}

impl Quick {
    pub const ALL: [Quick; 6] = [
        Quick::Letters,
        Quick::FRow,
        Quick::Numbers,
        Quick::Arrows,
        Quick::Modifiers,
        Quick::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Quick::Letters => "Letters",
            Quick::FRow => "F-row",
            Quick::Numbers => "Numbers",
            Quick::Arrows => "Arrows",
            Quick::Modifiers => "Modifiers",
            Quick::Other => "Other",
        }
    }

    fn matches_named(self, l: &str) -> bool {
        match self {
            Quick::Letters => {
                let mut c = l.chars();
                matches!((c.next(), c.next()), (Some(a), None) if a.is_alphabetic())
            }
            Quick::FRow => {
                l.len() > 1 && l.starts_with('F') && l[1..].chars().all(|c| c.is_ascii_digit())
            }
            Quick::Numbers => l.len() == 1 && l.chars().all(|c| c.is_ascii_digit()),
            Quick::Arrows => matches!(l, "\u{2191}" | "\u{2193}" | "\u{2190}" | "\u{2192}"),
            Quick::Modifiers => {
                matches!(l, "SHIFT" | "CTRL" | "ALT" | "WIN" | "FN" | "CAPS" | "TAB")
            }
            Quick::Other => false,
        }
    }

    fn matches(self, l: &str) -> bool {
        match self {
            Quick::Other => ![
                Quick::Letters,
                Quick::FRow,
                Quick::Numbers,
                Quick::Arrows,
                Quick::Modifiers,
            ]
            .iter()
            .any(|q| q.matches_named(l)),
            q => q.matches_named(l),
        }
    }
}

/// A key with an LED: its selection id (keymap slot, or the LED slot for the
/// ISO `<` key), label and place on the board.
struct Item {
    slot: usize,
    label: &'static str,
    row: u8,
    col: u16,
    width: u16,
}

fn items(layout: &LayoutDef) -> Vec<Item> {
    let keys = layout
        .keys
        .iter()
        .filter(|k: &&PhysicalKey| led_slot(k.slot).is_some())
        .map(|k| Item {
            slot: k.slot,
            label: k.label,
            row: k.row,
            col: k.col,
            width: k.width,
        });
    let fixed = layout.fixed_keys.iter().filter_map(|f| {
        Some(Item {
            slot: f.led?,
            label: f.label,
            row: f.row,
            col: f.col,
            width: f.width,
        })
    });
    keys.chain(fixed).collect()
}

/// The keys of a group that have an LED.
pub fn quick_select(layout: &LayoutDef, q: Quick) -> HashSet<usize> {
    items(layout)
        .into_iter()
        .filter(|k| q.matches(k.label))
        .map(|k| k.slot)
        .collect()
}

pub fn all_keys(layout: &LayoutDef) -> HashSet<usize> {
    items(layout).into_iter().map(|k| k.slot).collect()
}

pub fn invert(layout: &LayoutDef, selection: &HashSet<usize>) -> HashSet<usize> {
    all_keys(layout)
        .into_iter()
        .filter(|s| !selection.contains(s))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Horizontal,
    Vertical,
    Diagonal,
    /// From the middle of the selection outwards.
    Radial,
}

fn to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(l: f32) -> u8 {
    let c = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Where each selected key sits along the gradient, 0 to 1.
fn spread(layout: &LayoutDef, selection: &HashSet<usize>, dir: Direction) -> Vec<(usize, f32)> {
    let keys: Vec<Item> = items(layout)
        .into_iter()
        .filter(|k| selection.contains(&k.slot))
        .collect();
    let xy = |k: &Item| ((k.col as f32 + k.width as f32 / 2.0) / 4.0, k.row as f32);
    let n = keys.len().max(1) as f32;
    let (cx, cy) = keys.iter().fold((0.0, 0.0), |a, k| {
        let (x, y) = xy(k);
        (a.0 + x / n, a.1 + y / n)
    });
    let pos = |k: &Item| {
        let (x, y) = xy(k);
        match dir {
            Direction::Horizontal => x,
            Direction::Vertical => y,
            Direction::Diagonal => x + y,
            // Rows are taller than the columns are wide.
            Direction::Radial => ((x - cx).powi(2) + ((y - cy) * 1.5).powi(2)).sqrt(),
        }
    };
    let lo = keys.iter().map(pos).fold(f32::MAX, f32::min);
    let hi = keys.iter().map(pos).fold(f32::MIN, f32::max);
    keys.iter()
        .map(|k| {
            let t = if hi > lo {
                (pos(k) - lo) / (hi - lo)
            } else {
                0.0
            };
            (k.slot, t)
        })
        .collect()
}

/// Colours for the selected keys, blending from `from` to `to` across the
/// selection in linear light. Returns (selection id, colour).
pub fn gradient(
    layout: &LayoutDef,
    selection: &HashSet<usize>,
    from: [u8; 3],
    to: [u8; 3],
    dir: Direction,
) -> Vec<(usize, [u8; 3])> {
    spread(layout, selection, dir)
        .into_iter()
        .map(|(slot, t)| {
            let mix = |a: u8, b: u8| {
                let (a, b) = (to_linear(a), to_linear(b));
                to_srgb(a + (b - a) * t)
            };
            (
                slot,
                [
                    mix(from[0], to[0]),
                    mix(from[1], to[1]),
                    mix(from[2], to[2]),
                ],
            )
        })
        .collect()
}

/// Every hue from red to violet across the selection.
pub fn rainbow(
    layout: &LayoutDef,
    selection: &HashSet<usize>,
    dir: Direction,
) -> Vec<(usize, [u8; 3])> {
    spread(layout, selection, dir)
        .into_iter()
        .map(|(slot, t)| (slot, hue(t * 300.0)))
        .collect()
}

/// Full-strength colour at this hue (degrees).
fn hue(h: f32) -> [u8; 3] {
    let x = 1.0 - ((h / 60.0) % 2.0 - 1.0).abs();
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    [r, g, b].map(|c: f32| (c * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_data::layout::{layout, Variant};

    #[test]
    fn quick_groups_have_sensible_sizes() {
        let l = layout(Variant::Iso);
        let n = |q| quick_select(&l, q).len();
        assert!(n(Quick::Letters) >= 26, "letters {}", n(Quick::Letters));
        assert_eq!(n(Quick::FRow), 12);
        assert_eq!(n(Quick::Arrows), 4);
        assert!(n(Quick::Modifiers) >= 7);
        assert_eq!(n(Quick::Numbers), 10);
        assert!(n(Quick::Other) >= 8);
        let total: usize = Quick::ALL.iter().map(|q| n(*q)).sum();
        assert_eq!(total, all_keys(&l).len());
    }

    #[test]
    fn invert_is_the_complement() {
        let l = layout(Variant::Iso);
        let a = quick_select(&l, Quick::Letters);
        let b = invert(&l, &a);
        assert!(a.is_disjoint(&b));
        assert_eq!(a.len() + b.len(), all_keys(&l).len());
    }

    #[test]
    fn gradient_goes_from_one_end_to_the_other() {
        let l = layout(Variant::Iso);
        let sel = all_keys(&l);
        let g = gradient(&l, &sel, [255, 0, 0], [0, 0, 255], Direction::Horizontal);
        let left = l.keys.iter().min_by_key(|k| k.col).unwrap().slot;
        let right = l.keys.iter().max_by_key(|k| k.col + k.width).unwrap().slot;
        let c = |s| g.iter().find(|(k, _)| *k == s).unwrap().1;
        assert_eq!(c(left)[0], 255);
        assert!(c(right)[2] > 200);
        let one: HashSet<usize> = [left].into();
        assert_eq!(
            gradient(&l, &one, [1, 2, 3], [9, 9, 9], Direction::Vertical),
            vec![(left, [1, 2, 3])]
        );
    }

    #[test]
    fn radial_starts_in_the_middle_and_rainbow_covers_the_hues() {
        let l = layout(Variant::Iso);
        let sel = all_keys(&l);
        let g = gradient(&l, &sel, [0, 0, 0], [255, 255, 255], Direction::Radial);
        assert_eq!(g.len(), sel.len());
        assert!(g.iter().any(|(_, c)| c[0] == 0));
        assert!(g.iter().any(|(_, c)| c[0] == 255));
        let r = rainbow(&l, &sel, Direction::Horizontal);
        assert!(r.iter().any(|(_, c)| c[0] == 255 && c[1] < 20 && c[2] == 0));
        assert!(r.iter().any(|(_, c)| c[2] == 255));
        assert!(r.iter().all(|(_, c)| c.contains(&255)));
    }

    #[test]
    fn the_iso_less_key_is_selectable_and_gradients_use_linear_light() {
        let l = layout(Variant::Iso);
        assert!(all_keys(&l).contains(&108));
        assert!(!all_keys(&layout(Variant::Ansi)).contains(&108));
        let sel: HashSet<usize> = all_keys(&l);
        let g = gradient(&l, &sel, [0, 0, 0], [255, 255, 255], Direction::Diagonal);
        let mid = g
            .iter()
            .map(|(_, c)| c[0])
            .filter(|v| (100..200).contains(v))
            .count();
        assert!(mid > 0);
    }
}
