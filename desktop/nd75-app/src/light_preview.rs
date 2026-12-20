//! Key positions and small colour helpers shared by the live effects.

/// One key's position on the board: slot, and x/y as 0..1 across the board.
#[derive(Clone, Copy, Debug)]
pub struct KeyPos {
    pub slot: usize,
    pub x: f32,
    pub y: f32,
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

pub(crate) fn hsv(h: f32) -> [u8; 3] {
    eframe::egui::ecolor::Hsva::new(h.rem_euclid(1.0), 1.0, 1.0, 1.0).to_srgb()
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
