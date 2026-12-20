//! The keyboard's own lighting engine (firmware V1.03), as a pure model.
//!
//! A line-for-line port of the reference model in `docs/FIRMWARE_LED_EXACT.md`,
//! which was checked tick for tick against the firmware running in an
//! emulator. The tests here replay the golden vectors in `docs/led_vectors.json`.
//!
//! One [`Engine::tick`] is one SysTick of 0.5 ms. [`Engine::apply`] is the
//! lighting state packet, [`Engine::key`] a key press or release. The output
//! is the 16-bit compare value per LED, at most 253 (see [`Engine::pwm`]).
//!
//! Not modelled: the indicator LEDs (Caps, Win lock, link blink) and the
//! boot animations, which don't belong to a mode. Which random colour is
//! drawn is not reproducible on the keyboard either (it uses the live timer).

// A line-for-line port: index loops mirror the firmware's table walks.
#![allow(clippy::needless_range_loop)]

mod tables;

use tables::*;
pub use tables::{LED_LIST, SLOT_TO_LED};

/// LEDs that exist.
pub const LED_COUNT: usize = 83;
/// Entries in the plane arrays (LED numbers go up to 119).
const NPL: usize = 126;
const WLEN: i32 = 192;
const TRILEN: i32 = 96;
const DEC_A: i32 = 64;
const DEC_B: i32 = 128;

// RAM arrays of the firmware (addresses as in the firmware, offset 0x1400 in `mem`).
const A_CNT: usize = 0x14d3;
const A_P0: usize = 0x150f;
const A_P1: usize = 0x153c;
const A_P2: usize = 0x1569;
const A_Q0: usize = 0x1596;
const A_Q1: usize = 0x15a5;
const A_Q2: usize = 0x15b4;
const A_MASK: usize = 0x15c3;
const A_E: usize = 0x15ff;
const A_PH: usize = 0x168c;
const A_CT: usize = 0x170a;

/// Where the "random" colours come from.
#[derive(Clone, Copy, Debug)]
pub enum Random {
    /// The k-th draw picks table entry `(k*37+11) % 107`: the stub the golden
    /// vectors were made with.
    Stub,
    /// Any generator (xorshift), for display.
    Free(u64),
}

/// One lighting state packet, as the app sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Mode 0..=20 (state byte 0 minus one; 19 = off, 20 = per key).
    pub mode: u8,
    pub rgb: [u8; 3],
    pub rainbow: bool,
    /// Brightness index 0..=5 (state byte 9).
    pub brightness: u8,
    /// Speed index (state byte 10; the app uses 1..=5).
    pub speed: u8,
    /// State byte 11 (1 or 2 = flag set).
    pub direction: u8,
    /// Firmware colour index 0..=8 instead of the app colour (0xFF). Only the
    /// keyboard's own colour key sets this.
    pub colour_index: Option<u8>,
}

#[derive(Clone)]
pub struct Engine {
    col: i32,
    id: i32,
    mode: u8,
    frame: bool,
    recalc: bool,
    s5: i32,
    s6: i32,
    s9: i32,
    s0c: i32,
    s21: i32,
    fade: bool,
    bidx: usize,
    blevel: i32,
    sidx: usize,
    dir: bool,
    ph: [i32; 3],
    fdiv: i32,
    fpend: bool,
    base: i32,
    cnt: u16,
    rel: u16,
    rgb: [u8; 3],
    rainbow: bool,
    r: [u8; NPL],
    g: [u8; NPL],
    b: [u8; NPL],
    p: [u8; NPL],
    mem: [u8; 0x400],
    rcn: u64,
    random: Random,
    perkey: [Option<[u8; 3]>; 144],
}

fn addw(v: i32, add: i32) -> i32 {
    let v = v + add;
    if v >= WLEN {
        v - WLEN
    } else {
        v
    }
}

impl Engine {
    /// A keyboard that has just started: zeroed RAM, no effect running.
    pub fn new(random: Random) -> Self {
        Self {
            col: 0,
            id: 0,
            mode: 0,
            frame: false,
            recalc: false,
            s5: 0,
            s6: 0,
            s9: 0,
            s0c: 0,
            s21: 0,
            fade: false,
            bidx: 0,
            blevel: 0,
            sidx: 0,
            dir: false,
            ph: [0; 3],
            fdiv: 0,
            fpend: false,
            base: 0,
            cnt: 0,
            rel: 0,
            rgb: [0; 3],
            rainbow: false,
            r: [0; NPL],
            g: [0; NPL],
            b: [0; NPL],
            p: [0; NPL],
            mem: [0; 0x400],
            rcn: 0,
            random,
            perkey: [None; 144],
        }
    }

    // ---- RAM
    fn m(&self, a: usize) -> i32 {
        i32::from(self.mem[a - 0x1400])
    }
    fn ms(&mut self, a: usize, v: i32) {
        self.mem[a - 0x1400] = (v & 0xff) as u8;
    }

    // ---- colour helpers
    fn b01c(&mut self, led: usize, idx: usize) {
        self.r[led] = PALETTE[3 * idx];
        self.g[led] = PALETTE[3 * idx + 1];
        self.b[led] = PALETTE[3 * idx + 2];
    }
    fn bb06(&mut self, led: usize) {
        let k = self.rcn;
        self.rcn += 1;
        let i = match &mut self.random {
            Random::Stub => ((k * 37 + 11) % 107) as usize,
            Random::Free(s) => {
                let mut x = *s | 1;
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                *s = x;
                (x % 107) as usize
            }
        };
        self.r[led] = RANDOM_COLOURS[3 * i];
        self.g[led] = RANDOM_COLOURS[3 * i + 1];
        self.b[led] = RANDOM_COLOURS[3 * i + 2];
    }
    fn custom_fill(&mut self) {
        for i in 0..NPL {
            self.r[i] = self.rgb[0];
            self.g[i] = self.rgb[1];
            self.b[i] = self.rgb[2];
        }
    }
    fn b03a(&mut self) {
        self.p = [0; NPL];
    }
    fn is_rainbow(&self) -> bool {
        self.col == 8 || (self.col == 0xff && self.rainbow)
    }
    fn rand_lit(&mut self, led: usize) {
        if self.is_rainbow() {
            self.bb06(led);
        }
    }
    fn b118(&mut self) {
        if self.recalc {
            self.recalc = false;
            let sfac = i32::from(SPEED_FACTOR[self.sidx]);
            let v = (self.base * sfac) / 400;
            self.cnt = (v & 0xffff) as u16;
            self.rel = self.cnt;
        }
    }

    /// The lighting state packet (firmware `0x3B8E`).
    pub fn apply(&mut self, a: &Params) {
        self.col = a.colour_index.map_or(0xff, i32::from);
        self.rgb = a.rgb;
        self.rainbow = a.rainbow;
        self.dir = a.direction == 1 || a.direction == 2;
        self.mode = a.mode;
        self.bidx = usize::from(a.brightness.min(7));
        self.blevel = i32::from(BRIGHTNESS_LEVEL[self.bidx]);
        self.modeinit();
        self.sidx = usize::from(a.speed.min(7));
        self.recalc = true;
        self.b118();
    }

    /// Test hook: the reference harness sets a colour index after `apply`
    /// and re-runs the mode init, without the speed recalculation.
    #[cfg(test)]
    pub(super) fn force_colour(&mut self, c: u8) {
        self.col = i32::from(c);
        self.modeinit();
    }

    /// The per-key colours (the page at flash 0x9C00): slot to colour.
    pub fn set_perkey(&mut self, page: &[Option<[u8; 3]>; 144]) {
        self.perkey = *page;
    }

    /// Frame period in ms for a mode at a speed index, as the firmware times it
    /// (whole ticks of 0.5 ms). `rainbow` picks the variant some modes have.
    pub fn frame_ms(mode: u8, rainbow: bool, speed: u8) -> f32 {
        let base = match (mode, rainbow) {
            (0, _) | (3, _) => 300,
            (1, _) | (2, _) => 160,
            (4, _) => 700,
            (5, _) => 100,
            (6, _) => 240,
            (7, _) => 200,
            (8, true) | (18, true) => 80,
            (8, false) | (9, _) => 100,
            (10, _) | (11, _) => 80,
            (12, _) => 150,
            (13, _) | (16, _) | (19, _) => 400,
            (14, _) => 240,
            (15, _) => 200,
            (17, _) => 600,
            (18, false) => 350,
            _ => 300,
        };
        let sfac = i32::from(SPEED_FACTOR[usize::from(speed.min(7))]);
        ((base * sfac) / 400) as f32 / 2.0
    }

    /// The matrix scan index of the key that lights `led`, if any.
    pub fn led_to_kidx(led: usize) -> Option<usize> {
        (0..120).find(|&k| {
            let (c, r) = (
                usize::from(MATRIX_COL_ROW[2 * k]),
                usize::from(MATRIX_COL_ROW[2 * k + 1]),
            );
            r < 6 && COLUMN[8 * c + r] as usize == led
        })
    }

    // ---- mode inits
    fn reset_(&mut self, id: i32, base: i32, fade: bool) {
        self.b03a();
        self.base = base;
        self.recalc = true;
        self.id = id;
        self.fade = fade;
    }
    fn ci_std(&mut self) {
        if self.col < 8 {
            for i in 0..NPL {
                self.b01c(i, self.col as usize);
            }
        } else if self.col == 0xff && !self.rainbow {
            self.custom_fill();
        }
    }
    fn ci_rand_all(&mut self) {
        if self.col < 8 {
            for i in 0..NPL {
                self.b01c(i, self.col as usize);
            }
        } else if self.col == 0xff && !self.rainbow {
            self.custom_fill();
        } else {
            for i in 0..NPL {
                self.bb06(i);
            }
        }
    }
    /// The colour setup shared by the wave modes' standard (non-rainbow) path.
    fn colour_or(&mut self) -> bool {
        if self.col < 8 {
            for i in 0..NPL {
                self.b01c(i, self.col as usize);
            }
            true
        } else {
            self.col == 0xff && !self.rainbow && {
                self.custom_fill();
                true
            }
        }
    }

    fn modeinit(&mut self) {
        match self.mode {
            0 => self.i0(),
            1 => self.i1(),
            2 => self.i2(),
            3 => self.i3(),
            4 => self.i4(),
            5 => self.i5(),
            6 => self.i6(),
            7 => self.i7(),
            8 => self.i8(),
            9 => self.i9(),
            10 => self.i10(),
            11 => self.i11(),
            12 => self.i12(),
            13 => self.i13(),
            14 => self.i14(),
            15 => self.i15(),
            16 => self.i16(),
            17 => self.i17(),
            18 => self.i18(),
            19 => self.i19(),
            20 => self.i20(),
            _ => {}
        }
    }

    fn i0(&mut self) {
        if self.id != 1 {
            self.reset_(1, 300, false);
        }
        self.s6 = 0;
    }
    fn i1(&mut self) {
        if self.id != 7 {
            self.reset_(7, 160, false);
        }
        self.ci_std();
        for i in 0..NPL {
            self.p[i] = 0;
            self.ms(A_CT + i, 0);
        }
    }
    fn i2(&mut self) {
        if self.id != 9 {
            self.reset_(9, 160, false);
        }
        self.ci_rand_all();
        for i in 0..NPL {
            self.p[i] = 255;
            self.ms(A_CT + i, DEC_A - 1);
        }
    }
    fn i3(&mut self) {
        if self.id != 6 {
            self.base = 300;
            self.recalc = true;
            self.s5 = 0;
            self.id = 6;
            self.fade = false;
            for i in 0..NPL {
                self.p[i] = START_GLITTER[i];
            }
        }
        self.ci_rand_all();
    }
    fn i4(&mut self) {
        if self.id != 0x10 {
            self.b03a();
            self.base = 0x2bc;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0x10;
            self.fade = true;
        }
        self.ci_std();
        for c in 0..15 {
            let m = i32::from(START_FALLING[c]);
            self.ms(A_MASK + c, m);
            for r in 0..6 {
                if (m >> r) & 1 != 0 {
                    let led = COLUMN[8 * c + r] as usize;
                    self.p[led] = 255;
                    self.rand_lit(led);
                }
            }
        }
    }
    fn i5(&mut self) {
        self.b03a();
        self.s9 = 0xff;
        self.base = 100;
        self.recalc = true;
        self.id = 5;
        self.fade = false;
        self.s5 = 0;
        self.dir = false;
        for i in 0..NPL {
            let ph = i32::from(START_COLORFUL[i % 6]);
            self.ms(A_PH + i, ph);
            self.r[i] = WHEEL[ph as usize];
            self.g[i] = WHEEL[addw(ph, 0x40) as usize];
            self.b[i] = WHEEL[addw(ph, 0x80) as usize];
        }
        self.p = [255; NPL];
    }
    fn i6(&mut self) {
        if self.id != 2 {
            self.b03a();
            self.s9 = 0xff;
            self.base = 240;
            self.recalc = true;
            self.id = 2;
            self.fade = false;
            self.s5 = 0;
        }
        if self.col < 8 {
            for i in 0..NPL {
                self.b01c(i, self.col as usize);
            }
        } else if self.col == 0xff && !self.rainbow {
            self.custom_fill();
        } else {
            self.s21 = 0;
            for i in 0..NPL {
                self.b01c(i, 0);
            }
        }
    }
    fn i7(&mut self) {
        self.b03a();
        self.s9 = 0xff;
        self.base = 200;
        self.recalc = true;
        self.id = 3;
        self.fade = false;
        self.s5 = 0;
        self.ph = [0x40, 0x80, 0];
        for i in 0..NPL {
            self.r[i] = WHEEL[0x40];
            self.g[i] = WHEEL[0x80];
            self.b[i] = WHEEL[0];
        }
        self.p = [255; NPL];
    }
    fn i8(&mut self) {
        if self.id != 0x15 {
            self.b03a();
            self.base = 100;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0x15;
            self.fade = false;
            for rg in 0..9 {
                let st = i32::from(START_RINGS[rg]);
                self.ms(A_CNT + rg, st);
                for j in 0..12 {
                    self.p[RINGS[12 * rg + j] as usize] = TRIANGLE[st as usize];
                }
            }
        }
        if !self.colour_or() {
            self.cda2();
        }
    }
    fn cda2(&mut self) {
        self.b03a();
        self.base = 80;
        self.recalc = true;
        self.s5 = 0;
        self.id = 0x16;
        self.fade = false;
        self.dir = false;
        self.ph = [0x40, 0x80, 0];
        for rg in 0..9 {
            let t = i32::from(START_RINGS_RAINBOW[rg]);
            let (p0, p1, p2) = (addw(t, 0x40), addw(t, 0x80), addw(t, 0));
            self.ms(A_P0 + rg, p0);
            self.ms(A_P1 + rg, p1);
            self.ms(A_P2 + rg, p2);
            for j in 0..12 {
                let led = RINGS[12 * rg + j] as usize;
                self.r[led] = WHEEL[p0 as usize];
                self.g[led] = WHEEL[p1 as usize];
                self.b[led] = WHEEL[p2 as usize];
            }
        }
        self.p = [255; NPL];
    }
    /// Rainbow wave init shared by rows, columns and diagonals.
    fn wave_rb_init(&mut self, start: &[u8], leds_of: &dyn Fn(usize) -> Vec<usize>) {
        self.ph = [0x40, 0x80, 0];
        for g in 0..start.len() {
            let t = i32::from(start[g]);
            let (p0, p1, p2) = (addw(t, 0x40), addw(t, 0x80), addw(t, 0));
            self.ms(A_P0 + g, p0);
            self.ms(A_P1 + g, p1);
            self.ms(A_P2 + g, p2);
            for led in leds_of(g) {
                self.r[led] = WHEEL[p0 as usize];
                self.g[led] = WHEEL[p1 as usize];
                self.b[led] = WHEEL[p2 as usize];
            }
        }
        self.p = [255; NPL];
    }
    fn i9(&mut self) {
        if self.id != 0x14 {
            self.b03a();
            self.base = 100;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0x14;
            self.fade = false;
            for rw in 0..6 {
                let st = i32::from(START_ROWS[rw]);
                self.ms(A_CNT + rw, st);
                for c in 0..15 {
                    self.p[COLUMN[8 * c + rw] as usize] = TRIANGLE[st as usize];
                }
                if self.col == 8 {
                    for c in 0..15 {
                        self.bb06(COLUMN[8 * c + rw] as usize);
                    }
                }
            }
        }
        if !self.colour_or() {
            self.d54e();
        }
    }
    fn d54e(&mut self) {
        if self.id != 4 {
            self.b03a();
            self.base = 100;
            self.recalc = true;
            self.s5 = 0;
            self.id = 4;
            self.fade = false;
            self.ph = [0x40, 0x80, 0];
        }
        self.wave_rb_init(&START_ROWS_RAINBOW, &|g| {
            (0..15).map(|c| COLUMN[8 * c + g] as usize).collect()
        });
    }
    fn i10(&mut self) {
        if self.id != 0xa {
            self.b03a();
            self.base = 80;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0xa;
            self.fade = false;
            for c in 0..15 {
                let st = i32::from(START_COLS[c]);
                self.ms(A_CNT + c, st);
                for rw in 0..6 {
                    self.p[COLUMN[8 * c + rw] as usize] = TRIANGLE[st as usize];
                }
            }
        }
        if !self.colour_or() {
            self.d70c();
        }
    }
    fn d70c(&mut self) {
        if self.id != 0xb {
            self.b03a();
            self.base = 80;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0xb;
            self.fade = false;
            self.ph = [0x40, 0x80, 0];
        }
        self.wave_rb_init(&START_COLS_RAINBOW, &|g| {
            (0..6).map(|r| COLUMN[8 * g + r] as usize).collect()
        });
    }
    fn i11(&mut self) {
        if self.id != 0xc {
            self.b03a();
            self.base = 80;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0xc;
            self.fade = false;
            for d in 0..32 {
                let st = i32::from(START_DIAG[d]);
                self.ms(A_CNT + d, st);
                for j in 0..3 {
                    self.p[DIAGONALS[3 * d + j] as usize] = TRIANGLE[st as usize];
                }
            }
        }
        if !self.colour_or() {
            self.d3e0();
        }
    }
    fn d3e0(&mut self) {
        self.b03a();
        self.base = 80;
        self.recalc = true;
        self.s5 = 0;
        self.id = 0xd;
        self.fade = false;
        self.wave_rb_init(&START_DIAG_RAINBOW, &|g| {
            (0..3).map(|j| DIAGONALS[3 * g + j] as usize).collect()
        });
    }
    fn mzero(&mut self, a: usize, n: usize) {
        for i in 0..n {
            self.ms(a + i, 0);
        }
    }
    fn i12(&mut self) {
        if self.id != 8 {
            self.b03a();
            self.base = 150;
            self.recalc = true;
            self.s5 = 0;
            self.id = 8;
            self.fade = true;
            self.mzero(A_MASK, 30);
        }
        self.ci_std();
    }
    fn i13(&mut self) {
        if self.id != 0x13 {
            self.b03a();
            self.base = 400;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0x13;
            self.fade = false;
            self.s6 = 0;
            self.mzero(A_MASK, 30);
        }
        self.ci_std();
    }
    fn i14(&mut self) {
        if self.id != 0xf {
            self.b03a();
            self.base = 240;
            self.recalc = true;
            self.id = 0xf;
            self.fade = true;
            self.mzero(A_MASK, 60);
        }
        if self.col < 8 {
            for i in 0..NPL {
                self.b01c(i, self.col as usize);
            }
        } else if self.col == 0xff && !self.rainbow {
            self.custom_fill();
        } else if self.col == 0xff && self.rainbow {
            for i in 0..NPL {
                self.b01c(i, i & 7);
            }
        }
    }
    fn i15(&mut self) {
        if self.id != 0x11 {
            self.b03a();
            self.base = 200;
            self.recalc = true;
            self.id = 0x11;
            self.s6 = 0;
            self.s5 = 0;
            self.fade = true;
            self.dir = false;
        }
    }
    fn i16(&mut self) {
        if self.id != 0xe {
            self.b03a();
            self.base = 400;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0xe;
            self.fade = true;
            for c in 0..15 {
                let m = i32::from(START_PULSATING[c]);
                self.ms(A_E + c, m);
                for rw in 0..6 {
                    if (m >> (rw + 1)) & 1 != 0 {
                        self.p[COLUMN[8 * c + rw] as usize] = 255;
                    }
                }
            }
            self.s0c = 1;
        }
        if self.col < 8 {
            for i in 0..NPL {
                self.b01c(i, self.col as usize);
            }
        } else if self.col == 0xff && !self.rainbow {
            self.custom_fill();
        } else {
            for c in 0..15 {
                let m = self.m(A_E + c);
                for rw in 0..6 {
                    if (m >> (rw + 1)) & 1 != 0 {
                        let led = COLUMN[8 * c + rw] as usize;
                        self.p[led] = 255;
                        if self.col == 8 {
                            self.bb06(led);
                        }
                    }
                }
            }
        }
    }
    fn i17(&mut self) {
        if self.id != 0x18 {
            self.b03a();
            self.base = 600;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0x18;
            self.fade = true;
            self.dir = false;
        }
        self.ci_std();
        for c in 0..15 {
            let m = i32::from(START_TILT[c]);
            self.ms(A_MASK + c, m);
            for rw in 0..6 {
                if (m >> rw) & 1 != 0 {
                    let led = COLUMN[8 * c + rw] as usize;
                    self.p[led] = 255;
                    self.rand_lit(led);
                }
            }
        }
    }
    fn i18(&mut self) {
        if self.id != 0x17 {
            self.b03a();
            self.base = 350;
            self.recalc = true;
            self.id = 0x17;
            self.s6 = 0;
            self.s5 = 0;
            self.fade = true;
        }
        if !self.colour_or() {
            self.c9c4();
        }
    }
    fn c9c4(&mut self) {
        self.b03a();
        self.base = 80;
        self.recalc = true;
        self.s5 = 0;
        self.id = 0x1a;
        self.fade = false;
        self.ph = [0x40, 0x80, 0];
        for c in 0..15 {
            let t = i32::from(START_COLS_RAINBOW[c]);
            let (p0, p1, p2) = (addw(t, 0x40), addw(t, 0x80), addw(t, 0));
            self.ms(A_P0 + c, p0);
            self.ms(A_Q0 + c, p0);
            self.ms(A_P1 + c, p1);
            self.ms(A_Q1 + c, p1);
            self.ms(A_P2 + c, p2);
            self.ms(A_Q2 + c, p2);
            for rw in 0..6 {
                let led = COLUMN[8 * c + rw] as usize;
                self.r[led] = WHEEL[p0 as usize];
                self.g[led] = WHEEL[p1 as usize];
                self.b[led] = WHEEL[p2 as usize];
            }
        }
        self.p = [255; NPL];
    }
    fn i19(&mut self) {
        if self.id != 0x1c {
            self.b03a();
            self.base = 400;
            self.recalc = true;
            self.s5 = 0;
            self.id = 0x1c;
            self.fade = false;
            self.s6 = 0;
        }
    }
    fn i20(&mut self) {
        if self.id != 0x12 {
            self.id = 0x12;
            self.frame = true;
            self.b03a();
            self.fade = false;
        }
        self.perkey_render();
        self.frame = true;
    }
    fn perkey_render(&mut self) {
        for i in 0..144 {
            let led = SLOT_TO_LED[i] as usize;
            match self.perkey[i] {
                Some([r, g, b]) => {
                    self.r[led] = r;
                    self.g[led] = g;
                    self.b[led] = b;
                    self.p[led] = 255;
                }
                None => self.p[led] = 0,
            }
        }
    }

    // ---- time
    /// One SysTick (0.5 ms).
    pub fn tick(&mut self) {
        self.fdiv += 1;
        if self.fdiv > 2 {
            self.fdiv = 0;
            self.fpend = true;
        }
        self.cnt = self.cnt.wrapping_sub(1);
        if self.cnt == 0 {
            self.cnt = self.rel;
            self.frame = true;
        }
        if self.fpend {
            self.fpend = false;
            if self.fade {
                for v in self.p.iter_mut() {
                    if *v != 0 {
                        *v -= 1;
                    }
                }
            }
        }
        if self.frame {
            self.frame = false;
            self.run_effect();
        }
        self.b118();
    }

    /// Output of the LED at index `i` of [`LED_LIST`]: compare values 0..=253.
    pub fn pwm(&self, i: usize) -> [u8; 3] {
        let led = LED_LIST[i] as usize;
        let p = i32::from(self.p[led]);
        if p == 0 {
            return [0; 3];
        }
        let f = |c: u8| (((i32::from(c) * p) * self.blevel) >> 16) as u8;
        [f(self.r[led]), f(self.g[led]), f(self.b[led])]
    }

    /// Output of every LED in [`LED_LIST`] order.
    pub fn compose(&self) -> [[u8; 3]; LED_COUNT] {
        let mut o = [[0; 3]; LED_COUNT];
        for (i, v) in o.iter_mut().enumerate() {
            *v = self.pwm(i);
        }
        o
    }

    // ---- frame functions
    fn run_effect(&mut self) {
        match self.id {
            1 => self.f1(),
            2 => self.f2(),
            3 => self.f3(),
            4 => self.f4(),
            5 => self.f5(),
            6 => self.f6(),
            7 => self.f7(),
            8 => self.f8(),
            9 => self.f9(),
            10 => self.f10(),
            11 => self.f11(),
            12 => self.f12(),
            13 => self.f13(),
            14 => self.f14(),
            15 => self.f15(),
            16 => self.f16(),
            17 => self.f17(),
            18 => self.perkey_render(),
            19 => self.f19(),
            20 => self.f20(),
            21 => self.f21(),
            22 => self.f22(),
            23 => self.f23(),
            24 => self.f24(),
            26 => self.f26(),
            28 => self.b03a(),
            _ => {}
        }
    }
    fn f1(&mut self) {
        if self.s6 < 9 {
            let ring = self.s6 as usize;
            for j in 0..12 {
                let led = RINGS[12 * ring + j] as usize;
                if self.col < 8 {
                    self.b01c(led, self.col as usize);
                } else {
                    self.r[led] = GRADIENT[3 * ring];
                    self.g[led] = GRADIENT[3 * ring + 1];
                    self.b[led] = GRADIENT[3 * ring + 2];
                }
                self.p[led] = 255;
            }
            self.s6 += 1;
        }
        if self.col == 0xff {
            self.s6 = 0;
            for ring in 0..9 {
                for j in 0..12 {
                    let led = RINGS[12 * ring + j] as usize;
                    if self.rainbow {
                        self.r[led] = GRADIENT[3 * ring];
                        self.g[led] = GRADIENT[3 * ring + 1];
                        self.b[led] = GRADIENT[3 * ring + 2];
                    } else {
                        self.r[led] = self.rgb[0];
                        self.g[led] = self.rgb[1];
                        self.b[led] = self.rgb[2];
                    }
                    self.p[led] = 255;
                }
            }
            self.s6 = 9;
        }
    }
    fn f2(&mut self) {
        self.s9 = i32::from(DECAY[self.s5 as usize]);
        self.s5 = (self.s5 + 1) & 0xff;
        if self.s5 >= DEC_B {
            self.s5 = 0;
            if self.is_rainbow() {
                self.s21 = (self.s21 + 1) & 0xff;
                if self.s21 >= 8 {
                    self.s21 = 0;
                }
                for i in 0..NPL {
                    self.b01c(i, self.s21 as usize);
                }
            }
        }
        self.p = [self.s9 as u8; NPL];
    }
    fn f3(&mut self) {
        for k in 0..3 {
            self.ph[k] += 1;
            if self.ph[k] >= WLEN {
                self.ph[k] = 0;
            }
        }
        for i in 0..NPL {
            self.r[i] = WHEEL[self.ph[0] as usize];
            self.g[i] = WHEEL[self.ph[1] as usize];
            self.b[i] = WHEEL[self.ph[2] as usize];
        }
    }
    fn f5(&mut self) {
        for i in 0..NPL {
            let p = if self.dir {
                let mut p = self.m(A_PH + i) + 1;
                if p >= WLEN {
                    p -= WLEN;
                }
                p
            } else {
                let p = self.m(A_PH + i);
                if p == 0 {
                    WLEN - 1
                } else {
                    p - 1
                }
            };
            self.ms(A_PH + i, p);
            self.r[i] = WHEEL[p as usize];
            self.g[i] = WHEEL[addw(p, 0x40) as usize];
            self.b[i] = WHEEL[addw(p, 0x80) as usize];
        }
    }
    fn f6(&mut self) {
        for i in 0..NPL {
            if self.p[i] != 0 {
                self.p[i] -= 1;
            } else {
                self.p[i] = 255;
                if self.is_rainbow() {
                    self.bb06(i);
                }
            }
        }
    }
    fn f7(&mut self) {
        for i in 0..NPL {
            let c = self.m(A_CT + i);
            if c == DEC_A - 1 || c == 0 {
                continue;
            }
            let c = c - 1;
            self.ms(A_CT + i, c);
            self.p[i] = DECAY[c as usize];
        }
    }
    fn f9(&mut self) {
        for i in 0..NPL {
            let c = self.m(A_CT + i);
            if c == DEC_A - 1 || c == 0 {
                continue;
            }
            let c = (c + 1) & 0xff;
            self.ms(A_CT + i, c);
            self.p[i] = DECAY[c as usize];
        }
    }
    fn ctr_step(&mut self, idx: usize) -> i32 {
        let mut c = self.m(A_CNT + idx);
        if self.dir {
            c = (c + 1) & 0xff;
            if c >= TRILEN {
                c = 0;
            }
        } else {
            c = if c == 0 { TRILEN - 1 } else { c - 1 };
        }
        self.ms(A_CNT + idx, c);
        c
    }
    fn rb_step(&mut self, g: usize) {
        for a in [A_P0, A_P1, A_P2] {
            let mut v = self.m(a + g);
            if self.dir {
                v = (v + 1) & 0xff;
                if v >= WLEN {
                    v = 0;
                }
            } else {
                v = if v == 0 { WLEN - 1 } else { v - 1 };
            }
            self.ms(a + g, v);
        }
    }
    fn rb_colour(&mut self, g: usize, leds: &[usize]) {
        let (p0, p1, p2) = (self.m(A_P0 + g), self.m(A_P1 + g), self.m(A_P2 + g));
        for &led in leds {
            self.r[led] = WHEEL[p0 as usize];
            self.g[led] = WHEEL[p1 as usize];
            self.b[led] = WHEEL[p2 as usize];
        }
    }
    fn f21(&mut self) {
        for rg in 0..9 {
            let c = self.ctr_step(rg);
            for j in 0..12 {
                self.p[RINGS[12 * rg + j] as usize] = TRIANGLE[c as usize];
            }
        }
    }
    fn f22(&mut self) {
        for rg in 0..9 {
            self.rb_step(rg);
            let leds: Vec<usize> = (0..12).map(|j| RINGS[12 * rg + j] as usize).collect();
            self.rb_colour(rg, &leds);
        }
    }
    fn f20(&mut self) {
        for rw in 0..6 {
            let c = self.ctr_step(rw);
            for col in 0..15 {
                let led = COLUMN[8 * col + rw] as usize;
                self.p[led] = TRIANGLE[c as usize];
                if self.col == 8 {
                    self.bb06(led);
                }
            }
        }
    }
    fn f4(&mut self) {
        for rw in 0..6 {
            self.rb_step(rw);
            let leds: Vec<usize> = (0..15).map(|c| COLUMN[8 * c + rw] as usize).collect();
            self.rb_colour(rw, &leds);
        }
    }
    fn f10(&mut self) {
        for c in 0..15 {
            let v = self.ctr_step(c);
            for rw in 0..6 {
                self.p[COLUMN[8 * c + rw] as usize] = TRIANGLE[v as usize];
            }
        }
    }
    fn f11(&mut self) {
        for c in 0..15 {
            self.rb_step(c);
            let leds: Vec<usize> = (0..6).map(|rw| COLUMN[8 * c + rw] as usize).collect();
            self.rb_colour(c, &leds);
        }
    }
    fn f12(&mut self) {
        for d in 0..32 {
            let v = self.ctr_step(d);
            for j in 0..3 {
                self.p[DIAGONALS[3 * d + j] as usize] = TRIANGLE[v as usize];
            }
        }
    }
    fn f13(&mut self) {
        for d in 0..32 {
            self.rb_step(d);
            let leds: Vec<usize> = (0..3).map(|j| DIAGONALS[3 * d + j] as usize).collect();
            self.rb_colour(d, &leds);
        }
    }
    fn draw_masks(&mut self, arrays: &[usize]) {
        for c in 0..15 {
            let mut m = 0;
            for &a in arrays {
                m |= self.m(a + c);
            }
            for rw in 0..6 {
                if m & 1 != 0 {
                    let led = COLUMN[8 * c + rw] as usize;
                    self.p[led] = 255;
                    self.rand_lit(led);
                }
                m >>= 1;
            }
        }
    }
    fn f16(&mut self) {
        self.s5 = (self.s5 + 1) & 0xff;
        for c in 0..15 {
            let mut m = self.m(A_MASK + c);
            m = (m & 0x7f) << 1;
            if m >> 7 != 0 {
                m = 1;
            }
            self.ms(A_MASK + c, m);
            let mut mm = m;
            for rw in 0..6 {
                if mm & 1 != 0 {
                    let led = COLUMN[8 * c + rw] as usize;
                    self.p[led] = 255;
                    self.rand_lit(led);
                }
                mm >>= 1;
            }
        }
    }
    fn shift_ab(&mut self) {
        let (a, b) = (A_MASK, A_MASK + 15);
        for r0 in 1..15 {
            let v = self.m(a + r0);
            self.ms(a + r0 - 1, v);
            let j = 15 - r0;
            let v = self.m(b + j - 1);
            self.ms(b + j, v);
        }
        self.ms(a + 14, 0);
        self.ms(b, 0);
    }
    fn f8(&mut self) {
        self.shift_ab();
        self.draw_masks(&[A_MASK, A_MASK + 15]);
    }
    fn f19(&mut self) {
        self.b03a();
        self.shift_ab();
        self.draw_masks(&[A_MASK, A_MASK + 15]);
    }
    fn f15(&mut self) {
        let (a, b, c, d) = (A_MASK, A_MASK + 15, A_MASK + 30, A_MASK + 45);
        let v = self.m(a) >> 1;
        self.ms(a, v);
        let v = self.m(d) << 1;
        self.ms(d, v);
        for r0 in 1..15 {
            let av = self.m(a + r0);
            let t = self.m(a + r0 - 1) | av;
            self.ms(a + r0 - 1, t);
            self.ms(a + r0, av >> 1);
            let dv = self.m(d + r0);
            let t = self.m(d + r0 - 1) | dv;
            self.ms(d + r0 - 1, t);
            self.ms(d + r0, dv << 1);
        }
        let v = self.m(b + 14) >> 1;
        self.ms(b + 14, v);
        let v = self.m(c + 14) << 1;
        self.ms(c + 14, v);
        for r0 in (0..=13).rev() {
            let bv = self.m(b + r0);
            let t = self.m(b + r0 + 1) | bv;
            self.ms(b + r0 + 1, t);
            self.ms(b + r0, bv >> 1);
            let cv = self.m(c + r0);
            let t = self.m(c + r0 + 1) | cv;
            self.ms(c + r0 + 1, t);
            self.ms(c + r0, cv << 1);
        }
        self.draw_masks(&[a, b, c, d]);
    }
    fn f17(&mut self) {
        let n = LED_COUNT as i32;
        if self.dir {
            self.s5 = if self.s5 == 0 { n - 1 } else { self.s5 - 1 };
        } else {
            self.s5 = (self.s5 + 1) & 0xff;
            if self.s5 == n {
                self.s5 = 0;
            }
        }
        let led = LED_LIST[self.s5 as usize] as usize;
        self.p[led] = 255;
        if self.col < 8 {
            for i in 0..NPL {
                self.b01c(i, self.col as usize);
            }
        } else if self.col == 0xff && !self.rainbow {
            self.r[led] = self.rgb[0];
            self.g[led] = self.rgb[1];
            self.b[led] = self.rgb[2];
        } else {
            self.bb06(led);
        }
    }
    fn f14(&mut self) {
        for i in 0..9 {
            let v = self.m(A_E + i + 1);
            self.ms(A_E + i, v);
        }
        for r0 in (9..=13).rev() {
            let v = self.m(A_E + r0);
            self.ms(A_E + r0 + 1, v);
        }
        if self.s0c != 1 {
            let v = self.m(A_E + 9) >> 1;
            self.ms(A_E + 9, v);
            if v & 1 != 0 {
                self.s0c = 1;
            }
        } else {
            let v = (self.m(A_E + 9) & 0x7f) << 1;
            self.ms(A_E + 9, v);
            if (v & 0xff) >> 7 != 0 {
                self.s0c = 0;
            }
        }
        for c in 0..15 {
            let mut m = self.m(A_E + c) >> 1;
            for rw in 0..6 {
                if m & 1 != 0 {
                    let led = COLUMN[8 * c + rw] as usize;
                    self.p[led] = 255;
                    self.rand_lit(led);
                }
                m >>= 1;
            }
        }
    }
    fn f24(&mut self) {
        self.s5 = (self.s5 + 1) & 0xff;
        for c in 0..15 {
            let mut m = self.m(A_MASK + c);
            if self.dir {
                m = (m & 0x7f) << 1;
                if m >> 7 != 0 {
                    m = 1;
                }
            } else {
                m >>= 1;
                if m == 0 {
                    m = 0x20;
                }
            }
            self.ms(A_MASK + c, m);
            let mut mm = m;
            for rw in 0..6 {
                if mm & 1 != 0 {
                    let led = COLUMN[8 * c + rw] as usize;
                    self.p[led] = 255;
                    self.rand_lit(led);
                }
                mm >>= 1;
            }
        }
    }
    fn f23(&mut self) {
        if self.dir {
            self.s5 = if self.s5 == 0 { 14 } else { self.s5 - 1 };
        } else {
            self.s5 += 1;
            if self.s5 == 15 {
                self.s5 = 0;
            }
        }
        let n = self.s5 as usize;
        let la = [COLUMN[8 * n], COLUMN[8 * n + 2], COLUMN[8 * n + 4]];
        let k = 14 - n;
        let lb = [COLUMN[8 * k + 1], COLUMN[8 * k + 3], COLUMN[8 * k + 5]];
        let all: Vec<usize> = la.iter().chain(lb.iter()).map(|&l| l as usize).collect();
        for &l in &all {
            self.p[l] = 255;
        }
        if self.col == 8 {
            for &l in &all {
                self.bb06(l);
            }
        }
    }
    fn f26(&mut self) {
        for c in 0..15 {
            for a in [A_P0, A_P1, A_P2] {
                let mut v = (self.m(a + c) + 1) & 0xff;
                if v >= WLEN {
                    v = 0;
                }
                self.ms(a + c, v);
            }
            for a in [A_Q0, A_Q1, A_Q2] {
                let v = self.m(a + c);
                let v = if v == 0 { WLEN - 1 } else { v - 1 };
                self.ms(a + c, v);
            }
            for rw in 0..6 {
                let led = COLUMN[8 * c + rw] as usize;
                let use_q = if self.dir { rw & 1 == 1 } else { rw & 1 == 0 };
                let a = if use_q {
                    [A_Q0, A_Q1, A_Q2]
                } else {
                    [A_P0, A_P1, A_P2]
                };
                self.r[led] = WHEEL[self.m(a[0] + c) as usize];
                self.g[led] = WHEEL[self.m(a[1] + c) as usize];
                self.b[led] = WHEEL[self.m(a[2] + c) as usize];
            }
        }
    }

    /// A key press or release (firmware `0x33D0`). `kidx` is the matrix scan
    /// index, see [`Engine::led_to_kidx`]. Only the single-key, Explode,
    /// Launch and Ripples modes react.
    pub fn key(&mut self, kidx: usize, down: bool) {
        if kidx >= 120 {
            return;
        }
        let (col, row) = (
            usize::from(MATRIX_COL_ROW[2 * kidx]),
            usize::from(MATRIX_COL_ROW[2 * kidx + 1]),
        );
        let led = COLUMN[8 * col + row] as usize;
        match self.id {
            7 => {
                if down {
                    self.ms(A_CT + led, DEC_A - 1);
                    self.rand_lit(led);
                } else {
                    self.ms(A_CT + led, DEC_A - 2);
                }
                self.p[led] = DECAY[self.m(A_CT + led) as usize];
            }
            9 => {
                if down {
                    self.ms(A_CT + led, 0);
                } else {
                    self.ms(A_CT + led, 1);
                    self.rand_lit(led);
                }
                self.p[led] = DECAY[self.m(A_CT + led) as usize];
            }
            8 if down => {
                let mk = i32::from(ROW_BIT[row]);
                let (a, b) = (A_MASK, A_MASK + 15);
                let v = self.m(a + col) | mk;
                self.ms(a + col, v);
                let v = self.m(b + col) | mk;
                self.ms(b + col, v);
                for r0 in 1..15 {
                    let v = self.m(a + r0 - 1) | self.m(a + r0);
                    self.ms(a + r0 - 1, v);
                    let j = 15 - r0;
                    let v = self.m(b + j) | self.m(b + j - 1);
                    self.ms(b + j, v);
                }
                self.draw_masks(&[a, b]);
            }
            0xf if down => {
                let mk = i32::from(ROW_BIT[row]);
                for k in 0..4 {
                    self.ms(A_MASK + 15 * k + col, mk);
                }
                self.draw_masks(&[A_MASK, A_MASK + 15, A_MASK + 30, A_MASK + 45]);
            }
            0x13 if down => {
                self.ms(A_MASK + col, 0x3f);
                self.ms(A_MASK + 15 + col, 0x3f);
                self.draw_masks(&[A_MASK, A_MASK + 15]);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
