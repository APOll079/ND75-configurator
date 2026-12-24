//! What sits around the processor on the board: the screen, the 16 MB flash
//! chip, the clock chip and the battery gauge.

use crate::power::Power;
use crate::storage::{self, Armed, Memory, Op};

pub const LCD_W: usize = 135;
pub const LCD_H: usize = 240;

/// ST7789 screen controller (its datasheet's commands): windows, pixels,
/// sleep, display on and off, inversion and memory access order.
pub struct Lcd {
    /// What the glass would show with the light on, RGB565, row by row.
    pub fb: Vec<u16>,
    /// Counts up when the picture changes.
    pub generation: u64,
    on: bool,
    sleeping: bool,
    inverted: bool,
    madctl: u8,
    cmd: u8,
    args: Vec<u8>,
    x: (usize, usize),
    y: (usize, usize),
    at: (usize, usize),
    high: Option<u8>,
}

/// Where the glass starts in the controller's memory.
const OFFSET: (usize, usize) = (52, 40);

impl Default for Lcd {
    fn default() -> Self {
        Self {
            fb: vec![0; LCD_W * LCD_H],
            generation: 0,
            on: false,
            sleeping: true,
            inverted: false,
            madctl: 0,
            cmd: 0,
            args: Vec::new(),
            x: (OFFSET.0, OFFSET.0 + LCD_W - 1),
            y: (OFFSET.1, OFFSET.1 + LCD_H - 1),
            at: OFFSET,
            high: None,
        }
    }
}

impl Lcd {
    pub fn command(&mut self, b: u8) {
        self.cmd = b;
        self.args.clear();
        self.high = None;
        match b {
            0x2C => self.at = (self.x.0, self.y.0),
            // Software reset.
            0x01 => (self.on, self.sleeping, self.madctl) = (false, true, 0),
            0x10 | 0x11 => self.show(self.on, b == 0x10),
            0x28 | 0x29 => self.show(b == 0x29, self.sleeping),
            0x20 | 0x21 if self.inverted != (b == 0x21) => {
                self.inverted = b == 0x21;
                self.recolour(|v| !v);
            }
            _ => {}
        }
    }

    fn show(&mut self, on: bool, sleeping: bool) {
        if (on, sleeping) != (self.on, self.sleeping) {
            (self.on, self.sleeping) = (on, sleeping);
            self.generation += 1;
        }
    }

    /// As the controller starts, its memory empty.
    pub(crate) fn lose_power(&mut self) {
        *self = Self {
            generation: self.generation + 1,
            ..Self::default()
        };
    }

    /// Whether the panel shows its memory at all.
    pub fn visible(&self) -> bool {
        self.on && !self.sleeping
    }

    fn recolour(&mut self, f: impl Fn(u16) -> u16) {
        self.fb.iter_mut().for_each(|v| *v = f(*v));
        self.generation += 1;
    }

    /// Where the pixel at this address lands on the glass, by MADCTL: MV
    /// swaps the axes, MX and MY mirror the 240 by 320 memory.
    fn glass(&self, (mut x, mut y): (usize, usize)) -> Option<(usize, usize)> {
        if self.madctl & 0x20 != 0 {
            (x, y) = (y, x);
        }
        if self.madctl & 0x40 != 0 {
            x = 239_usize.checked_sub(x)?;
        }
        if self.madctl & 0x80 != 0 {
            y = 319_usize.checked_sub(y)?;
        }
        let at = (x.checked_sub(OFFSET.0)?, y.checked_sub(OFFSET.1)?);
        (at.0 < LCD_W && at.1 < LCD_H).then_some(at)
    }

    pub fn data(&mut self, b: u8) {
        match self.cmd {
            0x2A | 0x2B => {
                self.args.push(b);
                if let [a, b, c, d] = self.args[..] {
                    let w = |h, l| usize::from(h) << 8 | usize::from(l);
                    let r = (w(a, b), w(c, d));
                    if self.cmd == 0x2A {
                        self.x = r;
                    } else {
                        self.y = r;
                    }
                }
            }
            0x36 => {
                // The order of red and blue.
                if (self.madctl ^ b) & 8 != 0 {
                    self.recolour(swap_red_blue);
                }
                self.madctl = b;
            }
            0x2C => match self.high.take() {
                None => self.high = Some(b),
                Some(h) => self.pixel(u16::from(h) << 8 | u16::from(b)),
            },
            _ => {}
        }
    }

    fn pixel(&mut self, v: u16) {
        // This panel wants inversion on (the firmware sends it at start), so
        // that shows the colours as they are.
        let mut v = if self.inverted { v } else { !v };
        if self.madctl & 8 != 0 {
            v = swap_red_blue(v);
        }
        if let Some((x, y)) = self.glass(self.at) {
            if self.fb[y * LCD_W + x] != v {
                self.fb[y * LCD_W + x] = v;
                self.generation += 1;
            }
        }
        self.at.0 += 1;
        if self.at.0 > self.x.1 {
            self.at = (self.x.0, self.at.1 + 1);
            if self.at.1 > self.y.1 {
                self.at.1 = self.y.0;
            }
        }
    }

    /// The window being drawn: left, top, width, height.
    pub fn window(&self) -> (usize, usize, usize, usize) {
        (
            self.x.0.saturating_sub(OFFSET.0),
            self.y.0.saturating_sub(OFFSET.1),
            (self.x.1 + 1).saturating_sub(self.x.0),
            (self.y.1 + 1).saturating_sub(self.y.0),
        )
    }
}

fn swap_red_blue(v: u16) -> u16 {
    v >> 11 | v & 0x07E0 | v << 11
}

/// 16 MB: the official driver's limit of 141 frames is what fits from
/// 0x740000 to 16 MiB (docs/FIRMWARE_RADIO_IMAGE.md section 7, M-H).
pub const CHIP_SIZE: usize = 16 << 20;

/// The SPI flash chip that holds the pictures, a W25Q-style part.
pub struct FlashChip {
    pub mem: Vec<u8>,
    /// Counts erases and writes.
    pub writes: u64,
    tx: Vec<u8>,
    /// The write enable latch, set by 06.
    enabled: bool,
    /// The erase or program under way; meanwhile only status is answered.
    pub(crate) op: Option<Op>,
}

impl Default for FlashChip {
    fn default() -> Self {
        Self::new(vec![0xFF; CHIP_SIZE])
    }
}

impl FlashChip {
    /// A chip with this on it.
    pub fn new(mem: Vec<u8>) -> Self {
        Self {
            mem,
            writes: 0,
            tx: Vec::new(),
            enabled: false,
            op: None,
        }
    }

    fn addr(&self) -> Option<usize> {
        let [_, a, b, c, ..] = self.tx[..] else {
            return None;
        };
        Some((usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c)) % self.mem.len())
    }

    pub fn select(&mut self) {
        self.tx.clear();
    }

    /// The end of a command: write enable, erase or program.
    pub(crate) fn deselect(&mut self, now: u64, armed: &mut Armed) {
        let tx = std::mem::take(&mut self.tx);
        if self.op.is_some() {
            return;
        }
        match tx[..] {
            [6] => self.enabled = true,
            [4] => self.enabled = false,
            [op @ (0x20 | 0x52 | 0xD8), a, b, c] if self.enabled => {
                let (size, time) = match op {
                    0x20 => (0x1000, storage::SECTOR_ERASE),
                    0x52 => (0x8000, storage::BLOCK32_ERASE),
                    _ => (0x1_0000, storage::BLOCK64_ERASE),
                };
                let a = usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c);
                self.start(armed, now, time, a & !(size - 1), size, size, None);
            }
            [2, a, b, c, ref data @ ..] if self.enabled && !data.is_empty() => {
                let a = usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c);
                // More than a page: the last 256 bytes count.
                let skip = data.len().saturating_sub(256);
                let data = data[skip..].to_vec();
                let a = a & !0xFF | (a + skip) & 0xFF;
                let time = storage::PAGE_PROGRAM;
                self.start(armed, now, time, a, 0x100, data.len(), Some(data));
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        armed: &mut Armed,
        now: u64,
        time: u64,
        at: usize,
        wrap: usize,
        len: usize,
        data: Option<Vec<u8>>,
    ) {
        let at = at % self.mem.len();
        let memory = Memory::Pictures;
        self.op = Some(Op::new(armed, memory, now, time, at, wrap, len, data));
    }

    /// Ends what is under way if its time is up. True if the power goes now.
    pub(crate) fn finish(&mut self, now: u64) -> bool {
        let Some(op) = self.op.take_if(|op| now >= op.until()) else {
            return false;
        };
        op.finish(&mut self.mem);
        self.writes += 1;
        self.enabled = false;
        op.cut
    }

    /// The power went.
    pub(crate) fn power_off(&mut self, now: u64) {
        if let Some(op) = self.op.take() {
            op.interrupt(&mut self.mem, now);
            self.writes += 1;
        }
        self.enabled = false;
        self.tx.clear();
    }

    pub fn transfer(&mut self, b: u8) -> u8 {
        let n = self.tx.len();
        let busy = self.op.is_some();
        match self.tx.first() {
            // Busy and write enable latch; repeats as long as it is clocked.
            Some(5) => u8::from(busy) | u8::from(self.enabled) << 1,
            Some(3) if n >= 4 && !busy => {
                // Only the count matters now, not what was clocked out.
                let v = self.mem[(self.addr().unwrap_or(0) + n - 4) % self.mem.len()];
                self.tx.push(b);
                v
            }
            // A W25Q128. The firmware never asks.
            Some(0x9F) if !busy => [0xEF, 0x40, 0x18][(n - 1).min(2)],
            _ => {
                self.tx.push(b);
                0xFF
            }
        }
    }

    /// Where a read that has just been started begins.
    pub fn read_from(&self) -> Option<usize> {
        (self.op.is_none() && self.tx.first() == Some(&3) && self.tx.len() == 4)
            .then(|| self.addr())
            .flatten()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub year: u8,
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Default for Time {
    fn default() -> Self {
        Self {
            year: 26,
            month: 1,
            day: 1,
            weekday: 4,
            hour: 0,
            minute: 0,
            second: 0,
        }
    }
}

impl Time {
    pub fn tick(&mut self) {
        fn carry(v: &mut u8, end: u8, start: u8) -> bool {
            *v += 1;
            let over = *v >= end;
            if over {
                *v = start;
            }
            over
        }
        if carry(&mut self.second, 60, 0)
            && carry(&mut self.minute, 60, 0)
            && carry(&mut self.hour, 24, 0)
        {
            carry(&mut self.weekday, 7, 0);
            let days = match self.month {
                2 if self.year.is_multiple_of(4) => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            if carry(&mut self.day, days + 1, 1) && carry(&mut self.month, 13, 1) {
                carry(&mut self.year, 100, 0);
            }
        }
    }

    fn reg(&self, r: u8) -> u8 {
        let v = match r {
            2 => self.second,
            3 => self.minute,
            4 => self.hour,
            5 => self.day,
            6 => self.weekday,
            7 => self.month,
            8 => self.year,
            // The alarm registers, off. The firmware acknowledges the last
            // byte it reads, so the chip goes on to register 9; its set top
            // bit leaves the data wire free for the stop.
            9..=12 => return 0x80,
            _ => 0,
        };
        ((v / 10) << 4) | (v % 10)
    }

    fn set_reg(&mut self, r: u8, v: u8) {
        let n = |mask: u8| ((v & mask) >> 4) * 10 + (v & 15);
        match r {
            2 => self.second = n(0x7F).min(59),
            3 => self.minute = n(0x7F).min(59),
            4 => self.hour = n(0x3F).min(23),
            5 => self.day = n(0x3F).clamp(1, 31),
            6 => self.weekday = v & 7,
            7 => self.month = n(0x1F).clamp(1, 12),
            8 => self.year = n(0xFF).min(99),
            _ => {}
        }
    }
}

/// The two chips on the I2C wires: clock (0xA2) and battery gauge (0xC6).
#[derive(Default)]
pub struct I2c {
    pub time: Time,
    pub power: Power,
    scl: bool,
    sda: bool,
    /// The chip pulls the data wire low.
    pulls: bool,
    bits: u8,
    byte: u8,
    state: State,
    chip: u8,
    reg: u8,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum State {
    #[default]
    Idle,
    Address,
    Register,
    Write,
    Read,
}

impl I2c {
    fn read_reg(&self) -> u8 {
        if self.chip == 0xA2 {
            return self.time.reg(self.reg);
        }
        self.power.read(self.reg)
    }

    fn write_reg(&mut self, v: u8) {
        if self.chip == 0xA2 {
            self.time.set_reg(self.reg, v);
        } else {
            self.power.write(self.reg, v);
        }
    }

    /// The level of the data wire.
    pub fn data(&self) -> bool {
        self.sda && !self.pulls
    }

    /// The processor's side of the two wires changed.
    pub fn wires(&mut self, scl: bool, sda: bool) {
        let (old_scl, old_sda) = (self.scl, self.sda);
        (self.scl, self.sda) = (scl, sda);
        if scl && old_scl && !self.pulls && old_sda != sda {
            // Data moving while the clock is high: start or stop.
            self.state = if sda { State::Idle } else { State::Address };
            self.bits = 0;
            return;
        }
        if self.state == State::Idle || scl == old_scl {
            return;
        }
        if scl {
            if self.bits < 8 && self.state != State::Read {
                self.byte = self.byte << 1 | sda as u8;
            }
            if self.bits == 8 && self.state == State::Read && sda {
                // Not acknowledged: that was the last byte.
                self.state = State::Idle;
            }
            self.bits += 1;
            return;
        }
        // The clock fell: the chip may change the data wire.
        self.pulls = false;
        if self.bits == 8 && self.state != State::Read {
            self.pulls = true;
            self.take();
            return;
        }
        if self.bits == 9 {
            self.bits = 0;
            if self.state == State::Address {
                self.state = if self.byte & 1 != 0 {
                    State::Read
                } else {
                    State::Register
                };
            } else if self.state == State::Register {
                self.state = State::Write;
            }
        }
        if self.state == State::Read && self.bits < 8 {
            if self.bits == 0 {
                self.byte = self.read_reg();
                self.reg = self.reg.wrapping_add(1);
            }
            self.pulls = self.byte >> (7 - self.bits) & 1 == 0;
        }
    }

    /// A whole byte came in.
    fn take(&mut self) {
        match self.state {
            State::Address => {
                self.chip = self.byte & !1;
                let gauge = self.chip == 0xC6 && !self.power.gauge_missing;
                if self.chip != 0xA2 && !gauge {
                    self.pulls = false;
                    self.state = State::Idle;
                }
            }
            State::Register => self.reg = self.byte,
            State::Write => {
                self.write_reg(self.byte);
                self.reg = self.reg.wrapping_add(1);
            }
            State::Idle | State::Read => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screen_obeys_sleep_inversion_and_rotation() {
        let mut l = Lcd::default();
        let send = |l: &mut Lcd, c: u8, d: &[u8]| {
            l.command(c);
            d.iter().for_each(|b| l.data(*b));
        };
        for c in [0x11, 0x21, 0x29] {
            l.command(c);
        }
        assert!(l.visible());
        let window = |l: &mut Lcd, x: u8, y: u8| {
            send(l, 0x2A, &[0, x, 0, x]);
            send(l, 0x2B, &[0, y, 0, y]);
            send(l, 0x2C, &[0xF8, 0x00]);
        };
        window(&mut l, 52, 40);
        assert_eq!(l.fb[0], 0xF800);
        l.command(0x20);
        assert_eq!(l.fb[0], 0x07FF);
        l.command(0x21);
        send(&mut l, 0x36, &[8]);
        assert_eq!(l.fb[0], 0x001F);
        // Half a turn: the far corner of the memory is the near one of the glass.
        send(&mut l, 0x36, &[0xC0]);
        window(&mut l, 53, 40);
        assert_eq!(l.fb[LCD_W * LCD_H - 1], 0xF800);
        l.command(0x28);
        assert!(!l.visible());
        l.command(0x29);
        l.command(0x10);
        assert!(!l.visible());
    }

    #[test]
    fn the_clock_rolls_over() {
        let mut t = Time {
            year: 27,
            month: 12,
            day: 31,
            weekday: 5,
            hour: 23,
            minute: 59,
            second: 59,
        };
        t.tick();
        assert_eq!(
            (t.year, t.month, t.day, t.weekday, t.hour),
            (28, 1, 1, 6, 0)
        );
        (t.month, t.day, t.hour, t.minute, t.second) = (2, 28, 23, 59, 59);
        t.tick();
        assert_eq!((t.month, t.day), (2, 29));
    }

    #[test]
    fn the_alarm_registers_leave_the_wire_free() {
        assert_eq!(Time::default().reg(9), 0x80);
    }

    #[test]
    fn the_flash_chip_programs_and_erases() {
        let mut f = FlashChip::default();
        let (mut now, mut armed) = (0, None);
        let mut send = |f: &mut FlashChip, b: &[u8]| {
            f.select();
            let r: Vec<u8> = b.iter().map(|b| f.transfer(*b)).collect();
            f.deselect(now, &mut armed);
            now += 1;
            r
        };
        let done = |f: &mut FlashChip| assert!(!f.finish(u64::MAX));
        // Nothing without write enable.
        send(&mut f, &[2, 0, 0x10, 0xFF, 1, 2]);
        done(&mut f);
        assert_eq!(f.mem[0x10FF], 0xFF);
        send(&mut f, &[6]);
        assert_eq!(send(&mut f, &[5, 0, 0])[1..], [2, 2]);
        send(&mut f, &[2, 0, 0x10, 0xFF, 1, 2]);
        // Busy: status says so, reads and writes are ignored.
        assert_eq!(send(&mut f, &[5, 0])[1], 3);
        assert_eq!(send(&mut f, &[3, 0, 0x10, 0xFF, 0])[4], 0xFF);
        send(&mut f, &[0x20, 0, 0x10, 0]);
        done(&mut f);
        // Done, and write enable has dropped. The page wraps.
        assert_eq!(send(&mut f, &[5, 0])[1], 0);
        assert_eq!((f.mem[0x10FF], f.mem[0x1000]), (1, 2));
        assert_eq!(send(&mut f, &[3, 0, 0x10, 0xFF, 0, 0])[4..], [1, 0xFF]);
        send(&mut f, &[0x20, 0, 0x10, 0]);
        done(&mut f);
        assert_eq!(f.mem[0x10FF], 1);
        send(&mut f, &[6]);
        send(&mut f, &[4]);
        send(&mut f, &[0x20, 0, 0x10, 0]);
        done(&mut f);
        assert_eq!(f.mem[0x10FF], 1);
        send(&mut f, &[6]);
        send(&mut f, &[0x20, 0, 0x10, 0]);
        done(&mut f);
        assert_eq!((f.mem[0x10FF], f.writes), (0xFF, 2));
    }
}
