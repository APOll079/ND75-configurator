//! Live lighting effects: pure frame generators. A frame is the colour of
//! every LED slot on the board at time `t`; nothing here touches USB.

use crate::light_preview::positions;
use nd75_data::layout::LayoutDef;
use nd75_protocol::perkey::led_slot;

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
/// speed slider (0..15 in the driver, 15 at first) sets a divider of
/// `15 - speed` ticks, at least 1. The app's speeds 1..5 are 3, 6, 9, 12, 15.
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

// Tables of the other seven effects, read from the same library
// (`UpdateStar`, `UpdateRain`, `UpdateBreath`, `UpdateSpring`,
// `UpdateVertical`, `UpdateRoll`, `UpdateRotate`; docs/FIRMWARE_NOTES.md,
// round 13). Row and column are the layout XML's `row_col`, codes are HID
// usage codes.

/// The 81 keys of the driver layout XML, in file order: LED slot, HID code, row, column.
const DRIVER_KEYS: [(u8, u8, u8, u8); 81] = [
    (1, 0x29, 0, 1),
    (2, 0x3A, 0, 2),
    (3, 0x3B, 0, 3),
    (4, 0x3C, 0, 4),
    (5, 0x3D, 0, 5),
    (6, 0x3E, 0, 6),
    (7, 0x3F, 0, 7),
    (8, 0x40, 0, 8),
    (9, 0x41, 0, 9),
    (10, 0x42, 0, 10),
    (11, 0x43, 0, 11),
    (12, 0x44, 0, 12),
    (13, 0x45, 0, 13),
    (119, 0x4C, 0, 14),
    (116, 0x49, 0, 15),
    (19, 0x35, 1, 1),
    (20, 0x1E, 1, 2),
    (21, 0x1F, 1, 3),
    (22, 0x20, 1, 4),
    (23, 0x21, 1, 5),
    (24, 0x22, 1, 6),
    (25, 0x23, 1, 7),
    (26, 0x24, 1, 8),
    (27, 0x25, 1, 9),
    (28, 0x26, 1, 10),
    (29, 0x27, 1, 11),
    (30, 0x2D, 1, 12),
    (31, 0x2E, 1, 13),
    (103, 0x2A, 1, 14),
    (118, 0x4B, 1, 15),
    (37, 0x2B, 2, 1),
    (38, 0x14, 2, 2),
    (39, 0x1A, 2, 3),
    (40, 0x08, 2, 4),
    (41, 0x15, 2, 5),
    (42, 0x17, 2, 6),
    (43, 0x1C, 2, 7),
    (44, 0x18, 2, 8),
    (45, 0x0C, 2, 9),
    (46, 0x12, 2, 10),
    (47, 0x13, 2, 11),
    (48, 0x2F, 2, 12),
    (49, 0x30, 2, 13),
    (85, 0x28, 2, 14),
    (121, 0x4E, 2, 15),
    (55, 0x39, 3, 1),
    (56, 0x04, 3, 2),
    (57, 0x16, 3, 3),
    (58, 0x07, 3, 4),
    (59, 0x09, 3, 5),
    (60, 0x0A, 3, 6),
    (61, 0x0B, 3, 7),
    (62, 0x0D, 3, 8),
    (63, 0x0E, 3, 9),
    (64, 0x0F, 3, 10),
    (65, 0x33, 3, 11),
    (66, 0x34, 3, 12),
    (110, 0x32, 3, 14),
    (73, 0xE1, 4, 0),
    (111, 0x64, 4, 1),
    (74, 0x1D, 4, 2),
    (75, 0x1B, 4, 3),
    (76, 0x06, 4, 4),
    (77, 0x19, 4, 5),
    (78, 0x05, 4, 6),
    (79, 0x11, 4, 7),
    (80, 0x10, 4, 8),
    (81, 0x36, 4, 9),
    (82, 0x37, 4, 10),
    (83, 0x38, 4, 11),
    (84, 0xE5, 4, 14),
    (101, 0x52, 4, 15),
    (91, 0xE0, 5, 0),
    (92, 0xE3, 5, 1),
    (93, 0xE2, 5, 2),
    (94, 0x2C, 5, 6),
    (96, 0xAF, 5, 11),
    (98, 0xE4, 5, 12),
    (99, 0x50, 5, 14),
    (100, 0x51, 5, 15),
    (102, 0x4F, 5, 16),
];

/// Brightness steps of the moving effects (library table at 0x100AF3A0).
const BRIGHT96: [u8; 96] = [
    0x18, 0x1A, 0x1D, 0x20, 0x23, 0x26, 0x29, 0x2C, 0x2F, 0x32, 0x35, 0x39, 0x3D, 0x41, 0x45, 0x49,
    0x4D, 0x51, 0x55, 0x59, 0x5E, 0x63, 0x68, 0x6D, 0x72, 0x77, 0x7C, 0x81, 0x86, 0x8C, 0x92, 0x98,
    0x9E, 0xA4, 0xAA, 0xB0, 0xB6, 0xBC, 0xC3, 0xCA, 0xD1, 0xD8, 0xDF, 0xE6, 0xED, 0xF4, 0xFB, 0xFF,
    0xFF, 0xFB, 0xF4, 0xED, 0xE6, 0xDF, 0xD8, 0xD1, 0xCA, 0xC3, 0xBC, 0xB6, 0xB0, 0xAA, 0xA4, 0x9E,
    0x98, 0x92, 0x8C, 0x86, 0x81, 0x7C, 0x77, 0x72, 0x6D, 0x68, 0x63, 0x5E, 0x59, 0x55, 0x51, 0x4D,
    0x49, 0x45, 0x41, 0x3D, 0x39, 0x35, 0x32, 0x2F, 0x2C, 0x29, 0x26, 0x23, 0x20, 0x1D, 0x1A, 0x18,
];

/// Dynamic Breathing brightness, one full swell in 128 steps (0x100AF560).
const BREATH128: [u8; 128] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x0A, 0x0C, 0x0E, 0x10, 0x12, 0x14, 0x16,
    0x18, 0x1A, 0x1D, 0x20, 0x23, 0x26, 0x29, 0x2C, 0x2F, 0x32, 0x35, 0x39, 0x3D, 0x41, 0x45, 0x49,
    0x4D, 0x51, 0x55, 0x59, 0x5E, 0x63, 0x68, 0x6D, 0x72, 0x77, 0x7C, 0x81, 0x86, 0x8C, 0x92, 0x98,
    0x9E, 0xA4, 0xAA, 0xB0, 0xB6, 0xBC, 0xC3, 0xCA, 0xD1, 0xD8, 0xDF, 0xE6, 0xED, 0xF4, 0xFB, 0xFF,
    0xFF, 0xFB, 0xF4, 0xED, 0xE6, 0xDF, 0xD8, 0xD1, 0xCA, 0xC3, 0xBC, 0xB6, 0xB0, 0xAA, 0xA4, 0x9E,
    0x98, 0x92, 0x8C, 0x86, 0x81, 0x7C, 0x77, 0x72, 0x6D, 0x68, 0x63, 0x5E, 0x59, 0x55, 0x51, 0x4D,
    0x49, 0x45, 0x41, 0x3D, 0x39, 0x35, 0x32, 0x2F, 0x2C, 0x29, 0x26, 0x23, 0x20, 0x1D, 0x1A, 0x18,
    0x16, 0x14, 0x12, 0x10, 0x0E, 0x0C, 0x0A, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x00,
];

/// Dynamic Breathing column colours as stored (G, R, B), columns 0 to 16 (0x100AF5E0).
const BREATH_COLS: [[u8; 3]; 17] = [
    [0x9E, 0x00, 0x7E],
    [0xBE, 0x00, 0x5E],
    [0xDE, 0x00, 0x2D],
    [0xFF, 0x00, 0x00],
    [0xDE, 0x1E, 0x00],
    [0xBE, 0x3E, 0x00],
    [0x9E, 0x5E, 0x00],
    [0x7E, 0x7E, 0x00],
    [0x5E, 0x9E, 0x00],
    [0x3E, 0xBE, 0x00],
    [0x1E, 0xDE, 0x00],
    [0x00, 0xFF, 0x00],
    [0x00, 0xDE, 0x1E],
    [0x00, 0xBE, 0x3E],
    [0x00, 0x9E, 0x5E],
    [0x00, 0x7E, 0x7E],
    [0x00, 0x5E, 0x9E],
];

/// Colorful Fountain: 9 rings of HID codes around H, 12 slots each (0x100AF418).
const RINGS: [[u8; 12]; 9] = [
    [
        0x0B, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ],
    [
        0x1C, 0x0A, 0x05, 0x11, 0x0D, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ],
    [
        0x23, 0x17, 0x09, 0x19, 0x2C, 0x10, 0x0E, 0x0C, 0x25, 0x24, 0x00, 0x00,
    ],
    [
        0x3F, 0x3E, 0x22, 0x15, 0x07, 0x06, 0x40, 0x41, 0x26, 0x12, 0x0F, 0x36,
    ],
    [
        0x3D, 0x21, 0x08, 0x16, 0x1B, 0x00, 0x42, 0x27, 0x13, 0x33, 0x37, 0xE6,
    ],
    [
        0x3C, 0x20, 0x1A, 0x04, 0x1D, 0xE2, 0x43, 0x2D, 0x2F, 0x34, 0x38, 0xE6,
    ],
    [
        0x3B, 0x1F, 0x14, 0xE3, 0x2E, 0x30, 0x44, 0xAF, 0xE4, 0x00, 0x00, 0x00,
    ],
    [
        0x3A, 0x1E, 0x2B, 0x39, 0xE1, 0xE0, 0x45, 0x2A, 0x31, 0x28, 0xE5, 0x50,
    ],
    [
        0x00, 0x29, 0x35, 0xE4, 0x4C, 0x00, 0x49, 0x4B, 0x4E, 0x4F, 0x51, 0x52,
    ],
];

/// Peak Revolving: 45 groups of three HID codes (0x100AF278).
const GROUPS: [[u8; 3]; 45] = [
    [0x00, 0x29, 0x3A],
    [0x35, 0x1E, 0x1F],
    [0x2B, 0x14, 0x1A],
    [0x39, 0x04, 0x00],
    [0xE1, 0x64, 0x1D],
    [0xE0, 0xE2, 0x00],
    [0x16, 0x1B, 0xE3],
    [0x07, 0x06, 0x00],
    [0x09, 0x19, 0x00],
    [0x0A, 0x05, 0x2C],
    [0x0B, 0x11, 0x00],
    [0x0D, 0x10, 0x00],
    [0x0E, 0x36, 0xE6],
    [0x0F, 0x37, 0xAF],
    [0x33, 0x38, 0x65],
    [0x34, 0x87, 0xE7],
    [0x32, 0xE5, 0xE4],
    [0x28, 0x00, 0x00],
    [0x00, 0x00, 0x00],
    [0x00, 0x00, 0x50],
    [0x00, 0x52, 0x51],
    [0x00, 0x00, 0x4F],
    [0x5C, 0x59, 0x62],
    [0x5D, 0x5E, 0x00],
    [0x5A, 0x5B, 0x58],
    [0x00, 0x63, 0x00],
    [0x60, 0x61, 0x57],
    [0x54, 0x55, 0x56],
    [0xD2, 0xD3, 0xD4],
    [0xD1, 0x53, 0x5F],
    [0x48, 0x4B, 0x4E],
    [0x47, 0x4A, 0x4D],
    [0x46, 0x49, 0x4C],
    [0x45, 0x00, 0x00],
    [0x44, 0x2A, 0x31],
    [0x43, 0x2E, 0x30],
    [0x42, 0x2D, 0x2F],
    [0x41, 0x27, 0x13],
    [0x40, 0x26, 0x12],
    [0x3F, 0x25, 0x0C],
    [0x3E, 0x24, 0x18],
    [0x00, 0x23, 0x1C],
    [0x3D, 0x22, 0x17],
    [0x3C, 0x21, 0x15],
    [0x3B, 0x20, 0x08],
];

/// Peak Revolving colour start per group (0x100AF300).
const GROUP_BASE: [u8; 45] = [
    0, 4, 9, 13, 18, 22, 27, 31, 36, 40, 45, 49, 54, 58, 63, 67, 72, 76, 81, 85, 90, 94, 99, 103,
    108, 112, 117, 121, 126, 130, 135, 139, 143, 147, 151, 155, 159, 163, 167, 171, 175, 178, 181,
    184, 188,
];

/// Peak Revolving brightness start per group (0x100AF248).
const GROUP_PHASE: [u8; 45] = [
    0, 4, 6, 8, 11, 13, 15, 17, 20, 22, 24, 26, 29, 31, 33, 34, 37, 39, 41, 43, 46, 48, 50, 52, 55,
    57, 59, 61, 64, 66, 68, 70, 73, 75, 77, 79, 82, 84, 86, 87, 89, 91, 92, 93, 95,
];

/// Following Currents colour start per column (0x100AF348).
const COLUMN_BASE: [u8; 17] = [
    0, 9, 18, 27, 36, 45, 55, 64, 73, 82, 91, 100, 108, 116, 124, 132, 140,
];

/// Following Currents brightness start per column (0x100AF330).
const COLUMN_PHASE: [u8; 17] = [
    0, 4, 9, 13, 18, 22, 27, 31, 36, 40, 45, 49, 54, 58, 63, 67, 72,
];

/// Rainbow Wave brightness start per row (0x100AF390).
const ROW_PHASE: [u8; 6] = [0, 16, 32, 48, 64, 72];

/// Starlight: start value of the per-key down-counter, in key order (0x100AF841, every second byte).
const STAR_START: [u8; 81] = [
    0x78, 0x17, 0x4F, 0x64, 0xC8, 0x9B, 0x91, 0x63, 0x2C, 0xB4, 0xD2, 0x0A, 0x82, 0x50, 0x0A, 0xD2,
    0x2D, 0xB4, 0x78, 0xD3, 0xFF, 0x14, 0x41, 0x64, 0x5A, 0xAF, 0xF0, 0x64, 0x3C, 0x0A, 0xF5, 0x4C,
    0xB4, 0xC8, 0x64, 0x1E, 0xC8, 0xB4, 0x23, 0xFA, 0x78, 0x5A, 0x46, 0xC8, 0x96, 0x23, 0x8C, 0x0A,
    0x7D, 0xEA, 0xC3, 0xA0, 0x41, 0x14, 0xD2, 0x9B, 0xE6, 0x17, 0x78, 0x64, 0xC8, 0x4B, 0x3C, 0x59,
    0x22, 0x17, 0xD2, 0x0A, 0x82, 0x50, 0xB4, 0xF5, 0x96, 0x50, 0x78, 0xE6, 0xFF, 0x1E, 0x1E, 0x64,
    0x5A,
];

/// Fluttering: start bit mask per column (0x100AF6E8).
const FLUTTER_MASK: [u8; 17] = [1, 4, 16, 2, 64, 8, 32, 2, 8, 64, 16, 1, 4, 64, 2, 8, 1];

/// The 107-colour palette of Starlight and Fluttering (0x100AF108).
const PALETTE: [[u8; 3]; 107] = [
    [0xFF, 0x00, 0x00],
    [0x00, 0x00, 0xFF],
    [0x00, 0xFF, 0x00],
    [0xFF, 0xFF, 0xFF],
    [0x00, 0xFF, 0xFF],
    [0xFF, 0x80, 0x00],
    [0xFF, 0xFF, 0x00],
    [0xFF, 0x00, 0x80],
    [0x29, 0x24, 0x21],
    [0xC0, 0xC0, 0xC0],
    [0x70, 0x8A, 0x87],
    [0x70, 0x80, 0x69],
    [0x80, 0x80, 0x69],
    [0xFF, 0xFF, 0xFF],
    [0xFA, 0xEB, 0xD7],
    [0xF0, 0xFF, 0xFF],
    [0xF5, 0xF5, 0xF5],
    [0xFF, 0xEB, 0xCD],
    [0xFF, 0xF8, 0xDC],
    [0xFC, 0xE6, 0xC9],
    [0xFF, 0xFA, 0xF0],
    [0xDC, 0xDC, 0xDC],
    [0xF8, 0xF8, 0xFF],
    [0xF0, 0xFF, 0xF0],
    [0xFA, 0xFF, 0xF0],
    [0xFA, 0xF0, 0xE6],
    [0xFF, 0xDE, 0xAD],
    [0xFD, 0xF5, 0xE6],
    [0xFF, 0xF5, 0xEE],
    [0xFF, 0xFA, 0xFA],
    [0xFF, 0x00, 0x00],
    [0x9C, 0x66, 0x1F],
    [0xE3, 0x17, 0x0D],
    [0xFF, 0x7F, 0x50],
    [0xB2, 0x22, 0x22],
    [0xB0, 0x17, 0x1F],
    [0xB0, 0x30, 0x60],
    [0xFF, 0xC0, 0xCB],
    [0x87, 0x26, 0x57],
    [0xFA, 0x80, 0x72],
    [0xFF, 0x63, 0x47],
    [0xFF, 0x45, 0x00],
    [0xFF, 0x00, 0xFF],
    [0xFF, 0xFF, 0x00],
    [0xE3, 0xCF, 0x57],
    [0xFF, 0x99, 0x12],
    [0xEB, 0x8E, 0x55],
    [0xFF, 0xE3, 0x84],
    [0xFF, 0xD7, 0x00],
    [0xDA, 0xA5, 0x69],
    [0xE3, 0xA8, 0x69],
    [0xFF, 0x61, 0x00],
    [0xFF, 0x61, 0x03],
    [0xED, 0x91, 0x21],
    [0xFF, 0x80, 0x00],
    [0xF5, 0xDE, 0xB3],
    [0x80, 0x2A, 0x2A],
    [0xA3, 0x94, 0x80],
    [0x8A, 0x36, 0x0F],
    [0x87, 0x33, 0x24],
    [0xD2, 0x69, 0x1E],
    [0xFF, 0x7D, 0x40],
    [0xF0, 0xE6, 0x8C],
    [0xBC, 0x8F, 0x8F],
    [0xC7, 0x61, 0x14],
    [0x73, 0x4A, 0x12],
    [0x5E, 0x26, 0x12],
    [0xA0, 0x52, 0x2D],
    [0x8B, 0x45, 0x13],
    [0xF4, 0xA4, 0x60],
    [0xD2, 0xB4, 0x8C],
    [0x00, 0x00, 0xFF],
    [0x3D, 0x59, 0xAB],
    [0x1E, 0x90, 0xFF],
    [0x0B, 0x17, 0x46],
    [0x03, 0xA8, 0x9E],
    [0x19, 0x19, 0x70],
    [0x33, 0xA1, 0xC9],
    [0x00, 0xC7, 0x8C],
    [0xB0, 0xE0, 0xE6],
    [0x41, 0x69, 0xE1],
    [0x6A, 0x5A, 0xCD],
    [0x87, 0xCE, 0xEB],
    [0x00, 0xFF, 0xFF],
    [0x38, 0x5E, 0x0F],
    [0x08, 0x2E, 0x54],
    [0x7F, 0xFF, 0xD4],
    [0x40, 0xE0, 0xD0],
    [0x00, 0xFF, 0x00],
    [0x7F, 0xFF, 0x00],
    [0x3D, 0x91, 0x40],
    [0x00, 0xC9, 0x57],
    [0x22, 0x8B, 0x22],
    [0x7C, 0xFC, 0x00],
    [0x32, 0xCD, 0x32],
    [0xBD, 0xFC, 0xC9],
    [0x6B, 0x8E, 0x23],
    [0x30, 0x80, 0x14],
    [0x2E, 0x8B, 0x57],
    [0x00, 0xFF, 0x7F],
    [0xA0, 0x20, 0xF0],
    [0x8A, 0x2B, 0xE2],
    [0xA0, 0x66, 0xD3],
    [0x99, 0x33, 0xFA],
    [0xDA, 0x70, 0xD6],
    [0xDD, 0xA0, 0xDD],
    [0x00, 0x00, 0x00],
];

/// A key as the driver's library sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DriverKey {
    code: u8,
    row: usize,
    col: usize,
    /// Position in the layout XML (the library's key list order).
    order: usize,
}

/// The driver key for LED slot `led`. The XML is the ISO board's; the ANSI
/// `\` key (LED 67) takes the place of the ISO `|\` (inferred, not in the XML).
fn driver_key(led: usize) -> Option<DriverKey> {
    if let Some(order) = DRIVER_KEYS.iter().position(|k| usize::from(k.0) == led) {
        let (_, code, row, col) = DRIVER_KEYS[order];
        return Some(DriverKey {
            code,
            row: usize::from(row),
            col: usize::from(col),
            order,
        });
    }
    (led == 67).then_some(DriverKey {
        code: 0x31,
        row: 2,
        col: 14,
        order: 57,
    })
}

/// `base` stepped back `steps` times round a loop of `len` (the library's
/// down-counters wrap from 0 to `len - 1`).
fn back(base: usize, steps: usize, len: usize) -> usize {
    (base % len + len - steps % len) % len
}

/// A channel scaled by a key brightness the way the frame writer does it:
/// `channel * brightness >> 8`.
fn lit(c: [u8; 3], b: u8) -> [u8; 3] {
    c.map(|x| ((u32::from(x) * u32::from(b)) >> 8) as u8)
}

/// Palette colour for a random number (the library takes `(rand() + n) & 0x7F`
/// and folds 107..=127 back by 106).
fn palette(r: u32) -> [u8; 3] {
    let v = (r & 0x7F) as usize;
    PALETTE[if v <= 106 { v } else { v - 106 }]
}

/// What the library's `rand()` returns: it calls `srand(0xE8)` before every
/// draw, so the C runtime gives the same number each time.
const RAND: u32 = 796;

/// Random colour number `n`. The library counts its draws 1..=100 and adds the
/// count to `rand()`, so the colours are a fixed walk through the palette.
fn nth_colour(n: usize) -> [u8; 3] {
    palette(RAND + ((n - 1) % 100) as u32 + 1)
}

/// Row the falling bit of column `col` is on after `update` updates (6 is off
/// the board).
fn flutter_row(col: usize, update: usize) -> usize {
    (FLUTTER_MASK[col].trailing_zeros() as usize + update) % 7
}

/// Colours drawn by Fluttering in the first `updates` updates. It draws in
/// every update, also while another effect is on.
fn flutter_draws(updates: usize) -> usize {
    let cols = FLUTTER_MASK.len();
    let on_board = |u| (0..cols).filter(|&c| flutter_row(c, u) < 6).count();
    updates / 7 * cols * 6 + (1..=updates % 7).map(on_board).sum::<usize>()
}

/// Colours drawn by Starlight up to and including key `order` in `update`.
fn star_draws(update: usize, order: usize) -> usize {
    let resets = |(i, &start): (usize, &u8)| {
        let until = if i <= order { update } else { update - 1 };
        let first = usize::from(start) + 1;
        if until < first {
            0
        } else {
            (until - first) / 256 + 1
        }
    };
    STAR_START.iter().enumerate().map(resets).sum()
}

/// The ring a code is in (a later ring wins for the two codes in two rings).
fn ring_of(code: u8) -> Option<usize> {
    RINGS.iter().rposition(|r| r.contains(&code))
}

/// The group a code is in.
fn group_of(code: u8) -> Option<usize> {
    GROUPS.iter().rposition(|g| g.contains(&code))
}

/// The colour a key shows in one of the seven decoded effects after `steps`
/// library updates, from the library's start state. `None` for other effects.
fn driver_rgb(fx: Fx, k: &DriverKey, steps: usize) -> Option<[u8; 3]> {
    Some(match fx {
        Fx::Starlight => {
            // Down-counter from a per-key start to 0, then back to 255 with
            // a new colour; brightness is the counter itself. One full turn in,
            // so every key has had a colour.
            let update = steps + 257;
            let start = usize::from(STAR_START[k.order]);
            let drawn = update - (update - start - 1) % 256;
            let n = flutter_draws(drawn - 1) + star_draws(drawn, k.order);
            lit(nth_colour(n), back(start, steps, 256) as u8)
        }
        Fx::Fluttering => {
            // One bit per column walks down the rows (7 positions, the last
            // off the board); a key gets a new colour when it passes. One
            // full turn in, so every key has had a colour.
            let update = steps + 7;
            let drawn = update - (flutter_row(k.col, update) + 7 - k.row) % 7;
            let in_update = (0..=k.col).filter(|&c| flutter_row(c, drawn) < 6);
            let n = flutter_draws(drawn - 1) + in_update.count();
            lit(nth_colour(n), 0xFF)
        }
        Fx::DynamicBreathing => {
            let [g, r, b] = BREATH_COLS[k.col];
            lit([r, g, b], BREATH128[steps % 128])
        }
        Fx::ColorfulFountain => {
            let ring = ring_of(k.code)?;
            let c = wheel_rgb(&WHEEL, 16 * ring + 0x40 + steps);
            lit(c, BRIGHT96[(8 * ring + steps) % 96])
        }
        Fx::RainbowWave => {
            let c = wheel_rgb(&WHEEL, back(0x40 + 0x20 * k.row, steps, 192));
            lit(c, BRIGHT96[back(usize::from(ROW_PHASE[k.row]), steps, 96)])
        }
        Fx::FollowingCurrents => {
            let c = wheel_rgb(
                &WHEEL,
                back(usize::from(COLUMN_BASE[k.col]) + 0x40, steps, 192),
            );
            lit(
                c,
                BRIGHT96[back(usize::from(COLUMN_PHASE[k.col]), steps, 96)],
            )
        }
        Fx::PeakRevolving => {
            let g = group_of(k.code)?;
            let c = wheel_rgb(&WHEEL, usize::from(GROUP_BASE[g]) + 0x40 + steps);
            lit(c, BRIGHT96[(usize::from(GROUP_PHASE[g]) + steps) % 96])
        }
        _ => return None,
    })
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

/// The driver's real-time effects. All but Static On and Turn Off follow the
/// library's per-key animators (library modes 4, 5, 7, 9, 10, 11, 12;
/// the random colours of Starlight and Fluttering included).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fx {
    StaticOn,
    /// Library `UpdateStar`.
    Starlight,
    /// Library `UpdateRain`.
    Fluttering,
    /// Library `UpdateBreath`.
    DynamicBreathing,
    /// Library `UpdateSpring`.
    ColorfulFountain,
    /// Library `UpdateVertical`.
    RainbowWave,
    /// Library `UpdateRoll`.
    FollowingCurrents,
    /// Library `UpdateRotate`.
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

    /// Whether the chosen colour is used. Only Static On does; the driver's
    /// other effects bring their own colours.
    pub fn uses_colour(self) -> bool {
        matches!(self, Fx::StaticOn)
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
    match fx {
        Fx::StaticOn => (1.0, colour),
        // The seven decoded effects ignore the chosen colour and give the
        // library's final colour (brightness already applied). A key the
        // library does not light stays dark.
        Fx::Starlight
        | Fx::Fluttering
        | Fx::DynamicBreathing
        | Fx::ColorfulFountain
        | Fx::RainbowWave
        | Fx::FollowingCurrents
        | Fx::PeakRevolving => {
            let rgb = driver_key(k.led)
                .and_then(|dk| driver_rgb(fx, &dk, driver_steps(speed, t)))
                .unwrap_or([0; 3]);
            (1.0, rgb)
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

    /// The seven decoded effects at `steps` library updates for LED `led`.
    fn rgb_at(fx: Fx, led: usize, steps: usize) -> [u8; 3] {
        driver_rgb(fx, &driver_key(led).unwrap(), steps).unwrap()
    }

    #[test]
    fn driver_key_table_matches_the_layout_xml() {
        assert_eq!(DRIVER_KEYS.len(), 81);
        let mut leds: Vec<_> = DRIVER_KEYS.iter().map(|k| k.0).collect();
        leds.sort_unstable();
        leds.dedup();
        assert_eq!(leds.len(), 81);
        assert!(DRIVER_KEYS.iter().all(|k| k.2 < 6 && k.3 < 17));
        // Esc, H and the ISO `<` as in the XML.
        assert_eq!(driver_key(1).unwrap().code, 0x29);
        assert_eq!(driver_key(61).unwrap().code, 0x0B);
        let less = driver_key(111).unwrap();
        assert_eq!((less.code, less.row, less.col), (0x64, 4, 1));
        // Every key of the ISO board has one; the ANSI `\` is inferred.
        let iso = nd75_data::layout::layout(nd75_data::layout::Variant::Iso);
        assert!(live_keys(&iso).iter().all(|k| driver_key(k.led).is_some()));
        let ansi = nd75_data::layout::layout(nd75_data::layout::Variant::Ansi);
        assert!(live_keys(&ansi).iter().all(|k| driver_key(k.led).is_some()));
    }

    #[test]
    fn decoded_effects_match_the_library_arithmetic() {
        // Values from an independent walk of the library's counters and
        // tables (round 13): colour wheel, 96 or 128 step brightness,
        // `channel * brightness >> 8`.
        let cases: [(Fx, usize, usize, [u8; 3]); 60] = [
            (Fx::ColorfulFountain, 1, 0, [151, 0, 0]),
            (Fx::ColorfulFountain, 1, 37, [27, 0, 37]),
            (Fx::ColorfulFountain, 1, 1000, [27, 0, 46]),
            (Fx::ColorfulFountain, 61, 0, [0, 0, 23]),
            (Fx::ColorfulFountain, 61, 37, [0, 187, 136]),
            (Fx::ColorfulFountain, 61, 1000, [0, 208, 121]),
            (Fx::ColorfulFountain, 94, 0, [0, 76, 76]),
            (Fx::ColorfulFountain, 94, 37, [8, 222, 0]),
            (Fx::ColorfulFountain, 94, 1000, [17, 201, 0]),
            (Fx::ColorfulFountain, 25, 0, [0, 76, 76]),
            (Fx::ColorfulFountain, 25, 37, [8, 222, 0]),
            (Fx::ColorfulFountain, 25, 1000, [17, 201, 0]),
            (Fx::RainbowWave, 1, 0, [0, 0, 23]),
            (Fx::RainbowWave, 1, 37, [181, 0, 141]),
            (Fx::RainbowWave, 1, 1000, [201, 0, 127]),
            (Fx::RainbowWave, 61, 0, [254, 254, 0]),
            (Fx::RainbowWave, 61, 37, [0, 56, 1]),
            (Fx::RainbowWave, 61, 1000, [0, 46, 3]),
            (Fx::RainbowWave, 94, 0, [108, 0, 108]),
            (Fx::RainbowWave, 94, 37, [175, 4, 0]),
            (Fx::RainbowWave, 94, 1000, [157, 11, 0]),
            (Fx::RainbowWave, 25, 0, [0, 76, 76]),
            (Fx::RainbowWave, 25, 37, [2, 0, 93]),
            (Fx::RainbowWave, 25, 1000, [7, 0, 108]),
            (Fx::FollowingCurrents, 1, 0, [0, 3, 34]),
            (Fx::FollowingCurrents, 1, 37, [122, 0, 157]),
            (Fx::FollowingCurrents, 1, 1000, [165, 0, 175]),
            (Fx::FollowingCurrents, 61, 0, [0, 151, 0]),
            (Fx::FollowingCurrents, 61, 37, [0, 29, 37]),
            (Fx::FollowingCurrents, 61, 1000, [0, 29, 46]),
            (Fx::FollowingCurrents, 94, 0, [0, 128, 11]),
            (Fx::FollowingCurrents, 94, 37, [0, 18, 49]),
            (Fx::FollowingCurrents, 94, 1000, [0, 16, 60]),
            (Fx::FollowingCurrents, 25, 0, [0, 151, 0]),
            (Fx::FollowingCurrents, 25, 37, [0, 29, 37]),
            (Fx::FollowingCurrents, 25, 1000, [0, 29, 46]),
            (Fx::PeakRevolving, 1, 0, [0, 0, 23]),
            (Fx::PeakRevolving, 1, 37, [0, 187, 136]),
            (Fx::PeakRevolving, 1, 1000, [0, 208, 121]),
            (Fx::PeakRevolving, 61, 0, [0, 113, 42]),
            (Fx::PeakRevolving, 61, 37, [63, 169, 0]),
            (Fx::PeakRevolving, 61, 1000, [74, 151, 0]),
            (Fx::PeakRevolving, 94, 0, [0, 103, 60]),
            (Fx::PeakRevolving, 94, 37, [37, 181, 0]),
            (Fx::PeakRevolving, 94, 1000, [49, 163, 0]),
            (Fx::PeakRevolving, 25, 0, [7, 0, 34]),
            (Fx::PeakRevolving, 25, 37, [0, 91, 157]),
            (Fx::PeakRevolving, 25, 1000, [0, 127, 175]),
            (Fx::DynamicBreathing, 1, 0, [0, 0, 0]),
            (Fx::DynamicBreathing, 1, 37, [0, 73, 36]),
            (Fx::DynamicBreathing, 1, 1000, [0, 32, 16]),
            (Fx::DynamicBreathing, 61, 0, [0, 0, 0]),
            (Fx::DynamicBreathing, 61, 37, [48, 48, 0]),
            (Fx::DynamicBreathing, 61, 1000, [21, 21, 0]),
            (Fx::DynamicBreathing, 94, 0, [0, 0, 0]),
            (Fx::DynamicBreathing, 94, 37, [36, 61, 0]),
            (Fx::DynamicBreathing, 94, 1000, [16, 27, 0]),
            (Fx::DynamicBreathing, 25, 0, [0, 0, 0]),
            (Fx::DynamicBreathing, 25, 37, [48, 48, 0]),
            (Fx::DynamicBreathing, 25, 1000, [21, 21, 0]),
        ];
        for (fx, led, steps, want) in cases {
            assert_eq!(
                rgb_at(fx, led, steps),
                want,
                "{fx:?} led {led} step {steps}"
            );
        }
    }

    #[test]
    fn breathing_swells_in_the_column_colours() {
        // Step 0 is dark, step 64 is the top of the 128-step table (255).
        assert_eq!(rgb_at(Fx::DynamicBreathing, 3, 0), [0, 0, 0]);
        // F2 is column 3, stored (G, R, B) = (255, 0, 0): green.
        assert_eq!(rgb_at(Fx::DynamicBreathing, 3, 64), [0, 254, 0]);
        assert_eq!(rgb_at(Fx::DynamicBreathing, 3, 128), [0, 0, 0]);
        // Columns differ (the rainbow runs along the board).
        assert_ne!(
            rgb_at(Fx::DynamicBreathing, 1, 64),
            rgb_at(Fx::DynamicBreathing, 12, 64)
        );
    }

    #[test]
    fn fountain_leaves_the_iso_hash_and_less_dark() {
        // Neither code is in the driver's rings.
        for led in [110, 111] {
            for steps in [0, 50, 700] {
                let k = driver_key(led).unwrap();
                assert_eq!(driver_rgb(Fx::ColorfulFountain, &k, steps), None);
            }
        }
        assert_eq!(ring_of(0x0B), Some(0));
        assert_eq!(ring_of(0x1C), Some(1));
        // The two codes in two rings take the later one.
        assert_eq!(ring_of(0xE4), Some(8));
        assert_eq!(ring_of(0xE6), Some(5));
    }

    #[test]
    fn wave_and_currents_walk_one_wheel_step_per_update() {
        // Rainbow Wave counts down by one per update, Following Currents too,
        // Peak Revolving and the fountain count up.
        let a = driver_key(25).unwrap();
        let w0 = wheel_rgb(&WHEEL, back(0x40 + 0x20 * a.row, 0, 192));
        let w5 = wheel_rgb(&WHEEL, back(0x40 + 0x20 * a.row, 5, 192));
        assert_ne!(w0, w5);
        assert_eq!(back(3, 5, 96), 94);
        assert_eq!(back(0, 192, 192), 0);
        // After a full colour turn (192) and brightness turn (96 divides it)
        // the frame repeats.
        for fx in [
            Fx::ColorfulFountain,
            Fx::RainbowWave,
            Fx::FollowingCurrents,
            Fx::PeakRevolving,
        ] {
            for led in [1, 61, 94] {
                assert_eq!(rgb_at(fx, led, 5), rgb_at(fx, led, 5 + 192), "{fx:?}");
            }
        }
    }

    /// Hashes of 500 frames made by the driver's own library code, run in an
    /// emulator (tools/fw/driver_fx_emu.py).
    #[test]
    fn decoded_effects_equal_the_driver_library() {
        for (fx, want) in [
            (Fx::Starlight, 0x8447BA766DC4F4DF),
            (Fx::Fluttering, 0x2FF2DBDE189E501D),
            (Fx::DynamicBreathing, 0x7E3204324FBAEDA9),
            (Fx::ColorfulFountain, 0xF46691255405072D),
            (Fx::RainbowWave, 0x08612CE03C2689B1),
            (Fx::FollowingCurrents, 0xB99F76D452191FE8),
            (Fx::PeakRevolving, 0x721184FA884A1BFF),
        ] {
            let mut h: u64 = 0xCBF2_9CE4_8422_2325;
            for steps in 1..=500 {
                for (led, ..) in DRIVER_KEYS {
                    let k = driver_key(usize::from(led)).unwrap();
                    for c in driver_rgb(fx, &k, steps).unwrap_or([0; 3]) {
                        h = (h ^ u64::from(c)).wrapping_mul(0x100_0000_01B3);
                    }
                }
            }
            assert_eq!(h, want, "{fx:?}");
        }
    }

    #[test]
    fn starlight_counts_down_and_recolours_after_zero() {
        // Esc starts at 120 (table entry 0): bright 120 at step 0, black at
        // 120, then back to 255 with the next colour.
        assert_eq!(STAR_START[0], 120);
        let at = |n| rgb_at(Fx::Starlight, 1, n);
        assert_eq!(at(120), [0; 3]);
        let up = at(121);
        assert!(up.iter().any(|c| *c > 0));
        // Fading: never brighter than the step before, within one cycle.
        let sum = |c: [u8; 3]| c.iter().map(|x| u32::from(*x)).sum::<u32>();
        assert!(sum(at(122)) <= sum(up));
        assert!(sum(at(300)) <= sum(at(200)));
        // A new cycle picks a new colour.
        assert_ne!(up, at(121 + 256));
    }

    #[test]
    fn fluttering_keeps_a_colour_for_seven_updates() {
        // Esc (row 0, column 1): mask 4 (bit 2), so a hit at every
        // (2 + u) % 7 == 0.
        let at = |n| rgb_at(Fx::Fluttering, 1, n);
        for n in 5..12 {
            assert_eq!(at(n), at(5), "{n}");
        }
        assert_ne!(at(12), at(5));
        // Full key brightness: 0xFF scales a channel by 255/256.
        assert!(at(5).iter().all(|c| *c < 255));
    }

    #[test]
    fn decoded_effects_cover_the_board_and_move() {
        let iso = nd75_data::layout::layout(nd75_data::layout::Variant::Iso);
        let ks = live_keys(&iso);
        for fx in [
            Fx::Starlight,
            Fx::Fluttering,
            Fx::DynamicBreathing,
            Fx::ColorfulFountain,
            Fx::RainbowWave,
            Fx::FollowingCurrents,
            Fx::PeakRevolving,
        ] {
            let a = effect_frame(fx, W, 5, 5, &ks, 0.5);
            let b = effect_frame(fx, W, 5, 5, &ks, 3.0);
            assert_eq!(a.len(), ks.len());
            assert_ne!(a, b, "{fx:?} should move");
            assert!(a.iter().any(|(_, c)| *c != [0; 3]), "{fx:?}");
        }
    }

    #[test]
    fn decoded_effects_ignore_the_chosen_colour() {
        let ks = keys();
        for fx in [Fx::Starlight, Fx::RainbowWave, Fx::DynamicBreathing] {
            assert!(!fx.uses_colour());
            assert_eq!(
                effect_frame(fx, [1, 2, 3], 5, 5, &ks, 2.0),
                effect_frame(fx, [250, 5, 90], 5, 5, &ks, 2.0)
            );
        }
        assert!(Fx::StaticOn.uses_colour());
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
