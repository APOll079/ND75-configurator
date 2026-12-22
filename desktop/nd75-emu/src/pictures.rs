//! Stand-ins for the pictures that only exist on a real keyboard's flash chip:
//! a dark box with the words and marks the firmware's cursors point at, in the
//! firmware's own small font. Addresses as in docs/FIRMWARE_MAP_2.md 2.3.

use crate::devices::FlashChip;

const FONT: usize = 0x1552A;
const BACK: u16 = 0x10A3;
const BOX: u16 = 0x2966;
const INK: u16 = 0xDEFB;
const DIM: u16 = 0x6B4D;
const ACCENT: u16 = 0x0593;

/// Bytes of one full-screen picture.
const FRAME: usize = 0xFD20;
/// Where a level's bar starts inside its full-screen picture (row 60).
const BAR: usize = 0x3F48;
const BRIGHTNESS: usize = 0x124;
const SPEED: usize = 0x5_EFE4;
const EFFECTS: usize = 0x1C_7F5C;

/// The effects, in the firmware's order.
const EFFECT_NAMES: [&str; 20] = [
    "Static",
    "Single on",
    "Single off",
    "Glittering",
    "Falling",
    "Colorful",
    "Breath",
    "Spectrum",
    "Outward",
    "Scrolling",
    "Rolling",
    "Rotating",
    "Explode",
    "Launch",
    "Ripples",
    "Flowing",
    "Pulsating",
    "Tilt",
    "Shuttle",
    "Off",
];

/// The colours behind the colour page's cursor, after the first (rainbow).
const COLOURS: [u16; 8] = [
    0xF800, 0xFBE0, 0xFFE0, 0x07E0, 0x07FF, 0x001F, 0xF80F, 0xFFFF,
];

struct Picture<'a> {
    font: &'a [u8],
    w: usize,
    h: usize,
    px: Vec<u16>,
}

impl Picture<'_> {
    fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, colour: u16) {
        for row in y..(y + h).min(self.h) {
            for col in x..(x + w).min(self.w) {
                self.px[row * self.w + col] = colour;
            }
        }
    }

    /// Text centred on column `cx`; letters move closer if it is too wide.
    fn text(&mut self, cx: usize, y: usize, text: &str, colour: u16) {
        let gaps = text.len().saturating_sub(1).max(1);
        let step = (self.w.saturating_sub(6) / gaps).min(6);
        let width = step * text.len().saturating_sub(1) + 6;
        let x0 = cx.saturating_sub(width / 2);
        for (i, c) in text.bytes().enumerate() {
            let at = FONT + usize::from(c.saturating_sub(0x20)) * 12;
            let Some(glyph) = self.font.get(at..at + 12) else {
                continue;
            };
            for (dy, row) in glyph.iter().enumerate() {
                for dx in (0..6).filter(|dx| row >> dx & 1 != 0) {
                    self.fill(x0 + step * i + dx, y + dy, 1, 1, colour);
                }
            }
        }
    }

    fn title(&mut self, text: &str) {
        self.text(self.w / 2, 10, text, ACCENT);
    }

    fn words(&mut self, words: &[(usize, usize, &str)]) {
        for (cx, y, text) in words {
            self.text(*cx, *y, text, INK);
        }
    }

    /// A word filling a small icon, lit or not.
    fn icon(&mut self, word: &str, on: bool) {
        let ink = if on { ACCENT } else { DIM };
        self.text(self.w / 2, (self.h - 12) / 2, word, ink);
    }

    /// Five cells with `level` of them filled; `top` is the picture's first
    /// row on the screen.
    fn level(&mut self, level: usize, top: usize) {
        for i in 0..5 {
            let colour = if i < level { ACCENT } else { BOX };
            self.fill(18 + 21 * i, 120 - top, 16, 30, colour);
        }
        let number = [b'0' + level as u8];
        let number = std::str::from_utf8(&number).unwrap_or("");
        self.text(self.w / 2, 162 - top, number, INK);
    }

    fn battery(&mut self, bars: usize) {
        self.fill(3, 3, 32, 15, DIM);
        self.fill(4, 4, 30, 13, BACK);
        self.fill(35, 7, 2, 7, DIM);
        for i in 0..bars {
            self.fill(5 + 6 * i, 5, 4, 11, ACCENT);
        }
    }

    fn colours(&mut self) {
        self.title("Colour");
        for i in 0..9 {
            let (x, y) = ([17, 58, 100][i % 3], [66, 129, 192][i / 3]);
            match i.checked_sub(1) {
                Some(c) => self.fill(x, y, 20, 20, COLOURS[c]),
                // The first is all colours in turn.
                None => {
                    for (k, c) in [0xF800, 0x07E0, 0x001F].into_iter().enumerate() {
                        self.fill(x + 7 * k, y, 6, 20, c);
                    }
                }
            }
        }
    }

    /// One of the four pages of effects, six on each.
    fn effects(&mut self, page: usize) {
        self.title(["Effect 1/4", "Effect 2/4", "Effect 3/4", "Effect 4/4"][page]);
        for (i, name) in EFFECT_NAMES.iter().skip(6 * page).take(6).enumerate() {
            self.text([36, 99][i % 2], 85 + 43 * (i / 2), name, INK);
        }
    }

    fn draw(&mut self, addr: usize) {
        match addr {
            // Start-up picture and the user's, when none was sent.
            0x29_0100 => self.words(&[(67, 114, "ND75")]),
            0x74_0100 => self.words(&[(67, 108, "No picture"), (67, 124, "sent yet")]),
            // Menu pages, Chinese and English.
            0x17_2444 | 0x22_6E1C => {
                self.title("Menu 1/2");
                self.words(&[
                    (38, 108, "Connection"),
                    (100, 108, "System"),
                    (38, 194, "Effect"),
                    (100, 194, "Colour"),
                ]);
            }
            0x18_2164 | 0x23_6B3C => {
                self.title("Menu 2/2");
                self.words(&[
                    (38, 108, "Brightness"),
                    (100, 108, "Speed"),
                    (38, 194, "Volume"),
                    (100, 194, "Language"),
                ]);
            }
            0x10_D044 | 0x21_70FC => {
                self.title("Connection");
                self.words(&[
                    (38, 80, "USB"),
                    (97, 80, "2.4G"),
                    (38, 136, "BT1"),
                    (97, 136, "BT2"),
                    (38, 193, "BT3"),
                    (97, 193, "Back"),
                ]);
            }
            0x19_1E84 | 0x24_685C => {
                self.title("System");
                self.words(&[(43, 131, "Win"), (92, 131, "Mac")]);
            }
            0x1B_18C4 | 0x26_629C => {
                self.title("Language");
                self.words(&[(43, 130, "CN"), (91, 130, "EN")]);
            }
            0x1A_1BA4 | 0x25_657C => {
                self.title("Volume");
                self.words(&[(67, 120, "Fn - / Fn =")]);
            }
            0x0F_D324 | 0x20_73DC => self.colours(),
            // Volume keys, resting and pressed.
            0x28_CD46 => self.icon("+", false),
            0x28_D836 => self.icon("+", true),
            0x28_C446 => self.icon("-", false),
            0x28_C8C6 => self.icon("-", true),
            // Headings of the brightness and speed pages.
            0x1C_15E4 | 0x1C_4AA0 => self.title("Brightness"),
            0x1C_3042 | 0x1C_64FE => self.title("Speed"),
            // Linking: a dot moving along, for Bluetooth and then 2.4G.
            0x11_CD64 | 0x13_7BB4 => self.dots(0),
            0x13_0594 | 0x14_B3E4 => self.dots(1),
            0x13_40A4 | 0x14_EEF4 => self.dots(2),
            // Home screen status.
            0x28_A91A => self.icon("Num", true),
            0x28_A552 => self.icon("Num", false),
            0x28_9AFA => self.icon("Caps", true),
            0x28_9732 => self.icon("Caps", false),
            // Windows-key lock.
            0x28_C07E => self.icon("Lck", true),
            0x28_BCB6 => self.icon("Lck", false),
            0x28_B0AA => self.icon("Win", true),
            0x28_ACE2 => self.icon("Mac", true),
            0x28_B894 => self.icon("USB", true),
            0x28_B472 => self.icon("2.4G", true),
            0x28_8ACC => self.icon("BT1", true),
            0x28_8EEE => self.icon("BT2", true),
            0x28_9310 => self.icon("BT3", true),
            0x28_9EC2 => {
                self.battery(0);
                self.text(19, 5, "+", ACCENT);
            }
            0x28_636C..=0x28_843C if (addr - 0x28_636C).is_multiple_of(0x690) => {
                self.battery((addr - 0x28_636C) / 0x690);
            }
            _ => self.paged(addr),
        }
    }

    fn dots(&mut self, lit: usize) {
        for i in 0..3 {
            let colour = if i == lit { ACCENT } else { DIM };
            self.fill(46 + 18 * i, 25, 6, 6, colour);
        }
    }

    /// Pictures that come in a row, one full screen apart.
    fn paged(&mut self, addr: usize) {
        for base in [BRIGHTNESS, SPEED] {
            for level in 0..6 {
                let at = base + level * FRAME;
                if addr == at {
                    self.level(level, 0);
                } else if addr == at + BAR {
                    self.level(level, 60);
                }
            }
        }
        for page in 0..4 {
            if addr == EFFECTS + page * FRAME {
                self.effects(page);
            }
        }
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
    // The thin bars that mark the choice.
    if h <= 3 {
        return vec![ACCENT; w * h];
    }
    // Icons and other small pieces are a shade lighter than the page.
    let back = if w >= 135 { BACK } else { BOX };
    let mut p = Picture {
        font: flash,
        w,
        h,
        px: vec![back; w * h],
    };
    p.draw(addr);
    p.px
}
