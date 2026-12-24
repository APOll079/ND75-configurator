//! What the LED matrix is driven with, taken at the pins.
//!
//! The scan interrupt (0x611C) turns every row off, loads fifteen PWM match
//! registers (0x5D04), then sets one row pin high (0x5E08): three colours by
//! six rows. A column pin is low, and its LED lit, for `match` of the slice's
//! 256 ticks (SN32F290_MANUAL_CHECK section 2.2). A row that is all dark gets
//! no pin, so a value that is not renewed goes out.

use crate::board::HZ;

const P0: u32 = 0x4004_4000;
const P1: u32 = 0x4004_6000;
const P2: u32 = 0x4004_8000;
const P3: u32 = 0x4004_A000;
const CT16B0: u32 = 0x4000_0000;
const CT16B1: u32 = 0x4000_2000;
const CT16B2: u32 = 0x4000_4000;

/// The row pins of red, green and blue, in LED number order (0x5E08).
const ROWS: [[(u32, u32); 6]; 3] = [
    [(P0, 11), (P0, 8), (P3, 9), (P3, 12), (P3, 17), (P2, 11)],
    [(P1, 5), (P3, 8), (P3, 11), (P3, 16), (P2, 10), (P2, 13)],
    [(P1, 4), (P0, 9), (P3, 10), (P3, 13), (P3, 18), (P2, 12)],
];
/// The match register of each of the fifteen columns (0x5D04).
const MATCH: [u32; 15] = [
    CT16B1 + 0x30,
    CT16B1 + 0x34,
    CT16B1 + 0x40,
    CT16B2 + 0x24,
    CT16B2 + 0x28,
    CT16B2 + 0x2C,
    CT16B1 + 0x38,
    CT16B1 + 0x3C,
    CT16B1 + 0x44,
    CT16B2 + 0x20,
    CT16B0 + 0x20,
    CT16B1 + 0x48,
    CT16B0 + 0x2C,
    CT16B0 + 0x28,
    CT16B0 + 0x24,
];
/// The LED numbers of one row are this far apart from the next's.
const PER_ROW: usize = 21;
/// A frame takes about 3 ms. Assumed: longer than this without a row's turn
/// and it is seen as dark.
const HOLD: u64 = HZ / 100;

/// The row pins of a port, as a mask.
pub(crate) fn row_mask(port: u32) -> u32 {
    match port {
        P0 => 0x0B00,
        P1 => 0x0030,
        P2 => 0x3C00,
        P3 => 0x7_3F00,
        _ => 0,
    }
}

#[derive(Default)]
pub struct Leds {
    /// Duty of each colour, row and column, 0 to 256.
    duty: [[[u16; 15]; 6]; 3],
    /// When each row last had its turn.
    at: [[u64; 6]; 3],
}

impl Leds {
    /// `bits` of a port were set high.
    pub(crate) fn rows_on(&mut self, port: u32, bits: u32, now: u64, reg: impl Fn(u32) -> u32) {
        for (colour, rows) in ROWS.iter().enumerate() {
            for (row, (p, bit)) in rows.iter().enumerate() {
                if *p == port && bits >> bit & 1 != 0 {
                    for (d, a) in self.duty[colour][row].iter_mut().zip(MATCH) {
                        // A match past the slice's end never comes: lit all along.
                        *d = (reg(a) & 0xFFFF).min(256) as u16;
                    }
                    self.at[colour][row] = now;
                }
            }
        }
    }

    fn lit(&self, colour: usize, row: usize, now: u64) -> bool {
        self.at[colour][row] != 0 && now - self.at[colour][row] < HOLD
    }

    /// The colour of an LED by its number.
    pub(crate) fn colour(&self, led: usize, now: u64) -> [u8; 3] {
        let (row, column) = (led / PER_ROW, led % PER_ROW);
        if row >= 6 || column >= 15 {
            return [0; 3];
        }
        [0, 1, 2].map(|c| {
            if self.lit(c, row, now) {
                self.duty[c][row][column].min(255) as u8
            } else {
                0
            }
        })
    }

    /// All duties added up, for the current they draw.
    pub(crate) fn total(&self, now: u64) -> u32 {
        let mut sum = 0;
        for c in 0..3 {
            for row in 0..6 {
                if self.lit(c, row, now) {
                    sum += self.duty[c][row].iter().map(|d| u32::from(*d)).sum::<u32>();
                }
            }
        }
        sum
    }
}
