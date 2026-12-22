//! Stand-ins for the pictures that only exist on a real keyboard's flash chip:
//! a plain dark box with a word in it, in the firmware's own small font.

use crate::devices::FlashChip;

const FONT: usize = 0x1552A;
const BACK: u16 = 0x10A3;
const BOX: u16 = 0x2966;
const INK: u16 = 0xDEFB;
const LIT: u16 = 0x4E39;

/// A word at a place in the picture; `None` for x is centred.
type Words = &'static [(Option<usize>, usize, &'static str)];

const MENU_1: Words = &[(Some(20), 20, "Connection"), (Some(20), 40, "System")];

fn words(addr: usize) -> Words {
    match addr {
        0x290100 => &[(None, 114, "ND75")],
        0x740100 => &[(None, 108, "No picture"), (None, 124, "sent yet")],
        0x226E1C | 0x172444 => MENU_1,
        0x24685C | 0x191E84 => &[
            (None, 100, "System"),
            (Some(30), 130, "Win"),
            (Some(80), 130, "Mac"),
        ],
        0x26629C | 0x1B18C4 => &[(None, 100, "Language")],
        0x25657C => &[(None, 20, "Volume")],
        0x2073DC => &[(None, 12, "Colour")],
        0x28A91A | 0x28A552 => &[(None, 5, "Num")],
        _ => &[],
    }
}

/// A flash chip without pictures: one start and one user picture, both blank.
pub fn chip() -> FlashChip {
    let mut c = FlashChip::default();
    for a in [0x29_0000, 0x74_0000] {
        c.mem[a] = 1;
        // Shown for half a second.
        c.mem[a + 1] = 250;
    }
    c
}

pub fn stand_in(flash: &[u8], addr: usize, w: usize, h: usize) -> Vec<u16> {
    let full = w * h > 10_000;
    // The thin bars under a choice.
    if h <= 3 {
        return vec![LIT; w * h];
    }
    let mut px = vec![if full { BACK } else { BOX }; w * h];
    for (x, y, text) in words(addr) {
        let x0 = x.unwrap_or_else(|| w.saturating_sub(6 * text.len()) / 2);
        for (i, c) in text.bytes().enumerate() {
            let at = FONT + usize::from(c.saturating_sub(0x20)) * 12;
            let Some(glyph) = flash.get(at..at + 12) else {
                continue;
            };
            for (dy, row) in glyph.iter().enumerate() {
                for dx in (0..6).filter(|dx| row >> dx & 1 != 0) {
                    let (px_x, px_y) = (x0 + 6 * i + dx, y + dy);
                    if px_x < w && px_y < h {
                        px[px_y * w + px_x] = INK;
                    }
                }
            }
        }
    }
    px
}
