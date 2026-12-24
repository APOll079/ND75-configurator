//! Stand-ins for the pictures that only exist on a real keyboard's flash chip:
//! a dark box with the words and marks the firmware's cursors point at, in the
//! firmware's own small font. Addresses as in docs/FIRMWARE_MAP_2.md 2.3 and,
//! for the ones picked at run time, as the firmware asks for them
//! (tests/pictures.rs walks every screen). Also loading the user's own read of
//! the chip in their place.

use crate::devices::{FlashChip, LCD_H, LCD_W};
use crate::Emu;

const FONT: usize = 0x1552A;
/// Black, the colour the firmware puts behind its own text on these pages.
const BACK: u16 = 0x0000;
const BOX: u16 = 0x2966;
const INK: u16 = 0xDEFB;
const DIM: u16 = 0x6B4D;
const ACCENT: u16 = 0x0593;
const GOOD: u16 = 0x07E0;
const BAD: u16 = 0xF800;

/// Bytes of one full-screen picture.
const FRAME: usize = 0xFD20;
/// The row where the part of a page starts that is drawn again by itself, and
/// where that is in the full picture.
const BAR_ROW: usize = 60;
const BAR: usize = 2 * LCD_W * BAR_ROW;
const BRIGHTNESS: usize = 0x124;
const SPEED: usize = 0x5_EFE4;
/// The four effect pages, Chinese and English.
const EFFECTS: [usize; 2] = [0x0B_DEA4, 0x1C_7F5C];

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

    /// Five cells with `level` of them filled.
    fn level(&mut self, level: usize) {
        for i in 0..5 {
            let colour = if i < level { ACCENT } else { BOX };
            self.fill(18 + 21 * i, 120, 16, 30, colour);
        }
        let number = [b'0' + level as u8];
        let number = std::str::from_utf8(&number).unwrap_or("");
        self.text(self.w / 2, 162, number, INK);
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

    fn draw(&mut self, addr: usize) -> bool {
        match addr {
            // Start-up picture and the user's, when none was sent.
            0x29_0100 => self.words(&[(67, 108, "Start-up"), (67, 124, "picture")]),
            // Home: the firmware writes the clock, date and battery on it.
            0x27_5FBC => self.fill(8, 76, 119, 1, BOX),
            // Behind the linking and pairing screens, and the two results.
            // The firmware writes its words below, from row 140.
            0x12_0874 => self.title("Bluetooth"),
            0x13_B6C4 => self.title("2.4G receiver"),
            0x15_2A04 => self.tick(),
            0x16_2724 => self.cross(),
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
                // Where the pictures of the two keys come when pressed.
                self.fill(41, 58, 50, 28, BOX);
                self.text(66, 66, "+", DIM);
                self.fill(51, 192, 32, 18, BOX);
                self.text(67, 195, "-", DIM);
                self.words(&[(67, 114, "Fn = louder"), (67, 134, "Fn - quieter")]);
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
            // The other two systems; the menu offers neither.
            0x02_0694 => self.icon("OS3", true),
            0x02_0CEC => self.icon("OS4", true),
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
            _ => return self.paged(addr),
        }
        true
    }

    /// A tick above the words.
    fn tick(&mut self) {
        for i in 0..14 {
            self.fill(43 + i, 46 + i, 5, 5, GOOD);
        }
        for i in 0..28 {
            self.fill(56 + i, 59 - i, 5, 5, GOOD);
        }
    }

    fn cross(&mut self) {
        for i in 0..32 {
            self.fill(50 + i, 30 + i, 5, 5, BAD);
            self.fill(81 - i, 30 + i, 5, 5, BAD);
        }
    }

    fn dots(&mut self, lit: usize) {
        for i in 0..3 {
            let colour = if i == lit { ACCENT } else { DIM };
            self.fill(46 + 18 * i, 25, 6, 6, colour);
        }
    }

    /// Pictures that come in a row, one full screen apart.
    fn paged(&mut self, addr: usize) -> bool {
        for base in [BRIGHTNESS, SPEED] {
            for level in 0..6 {
                if addr == base + level * FRAME {
                    self.title(if base == SPEED { "Speed" } else { "Brightness" });
                    self.level(level);
                    return true;
                }
            }
        }
        for base in EFFECTS {
            for page in 0..4 {
                if addr == base + page * FRAME {
                    self.effects(page);
                    return true;
                }
            }
        }
        false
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
    render(flash, addr, w, h).0
}

/// The stand-in, and whether there is one for that address.
fn render(flash: &[u8], addr: usize, w: usize, h: usize) -> (Vec<u16>, bool) {
    // The thin bars that mark the choice.
    if h <= 3 {
        return (vec![ACCENT; w * h], [0, 0xB4, 0xF8].contains(&addr));
    }
    // Icons and other small pieces are a shade lighter than the page.
    let back = if w >= 135 { BACK } else { BOX };
    let mut p = Picture {
        font: flash,
        w,
        h,
        px: vec![back; w * h],
    };
    // A page from row 60 down, drawn again when only that part changes.
    if (w, h) == (LCD_W, LCD_H - BAR_ROW) && addr >= BAR {
        let (page, known) = render(flash, addr - BAR, LCD_W, LCD_H);
        return (page[BAR_ROW * LCD_W..].to_vec(), known);
    }
    let known = p.draw(addr);
    (p.px, known)
}

/// Full-screen pictures every read of the factory chip must hold: home and
/// the two English and Chinese first menu pages.
const MUST_HOLD: [usize; 3] = [0x27_5FBC, 0x22_6E1C, 0x17_2444];

/// Why a file is not a read of the picture chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpError {
    /// The chip holds 8 or 16 MB, and a dump is all of it.
    Size(usize),
    /// Nothing where the menu pictures are: a failed read, or another chip.
    NoPictures,
}

impl std::fmt::Display for DumpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size(n) => write!(f, "{n} bytes; a dump of the picture chip is 8 or 16 MB"),
            Self::NoPictures => f.write_str("no menu pictures in it"),
        }
    }
}

impl std::error::Error for DumpError {}

impl Emu {
    /// Uses the user's own read of the keyboard's picture chip, so the screen
    /// shows the real pictures, and starts the keyboard again. The dump
    /// replaces what was on the chip; call this before [`Self::restore`].
    /// [`Self::memory`] then saves only what differs from the dump.
    pub fn load_chip(&mut self, dump: &[u8]) -> Result<(), DumpError> {
        if ![8 << 20, 16 << 20].contains(&dump.len()) {
            return Err(DumpError::Size(dump.len()));
        }
        let blank = |a: usize| {
            let p = &dump[a..a + FRAME];
            p.iter().all(|b| *b == 0xFF) || p.iter().all(|b| *b == 0)
        };
        if MUST_HOLD.into_iter().any(blank) {
            return Err(DumpError::NoPictures);
        }
        self.dump = Some(dump.to_vec());
        self.board.chip = self.new_chip();
        self.power_cycle();
        Ok(())
    }

    /// Back to the stand-ins, on a chip with nothing sent to it.
    pub fn forget_chip(&mut self) {
        self.dump = None;
        self.board.chip = self.new_chip();
        self.power_cycle();
    }

    /// The chip as it was before anything was written to it.
    pub(crate) fn new_chip(&self) -> FlashChip {
        match &self.dump {
            Some(d) => FlashChip::new(d.clone()),
            None => chip(),
        }
    }

    /// Every picture the firmware has asked the chip for: address, width and
    /// height.
    pub fn pictures_asked(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        self.board.asked.iter().copied()
    }

    /// Those of them that would show as an empty box: nothing on the chip and
    /// no stand-in drawn for it.
    pub fn unlabelled_pictures(&self) -> Vec<(usize, usize, usize)> {
        let mem = &self.board.chip.mem;
        self.pictures_asked()
            .filter(|&(a, w, h)| {
                let end = (a + 2 * w * h).min(mem.len());
                mem[a.min(end)..end].iter().all(|b| *b == 0xFF)
                    && !render(&self.board.flash, a, w, h).1
            })
            .collect()
    }

    /// Changes a byte of the firmware's working memory: for tests that need
    /// what only the radio module could bring about.
    #[doc(hidden)]
    pub fn poke_ram(&mut self, at: usize, v: u8) {
        self.board.ram[at] = v;
    }
}
