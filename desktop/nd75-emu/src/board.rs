//! The microcontroller's memory and peripherals, as far as firmware V1.03
//! uses them.

use crate::cpu::Bus;
use crate::devices::{FlashChip, I2c, Lcd};
use crate::leds::{self, Leds};
use crate::matrix::Matrix;
use crate::pictures;
use crate::power::Load;
use std::collections::VecDeque;

pub const FLASH: usize = 0x4_0000;
const RAM: usize = 0x4000;
/// The processor clock.
pub const HZ: u64 = 48_000_000;

const P0: u32 = 0x4004_4000;
const P1: u32 = 0x4004_6000;
const P3: u32 = 0x4004_A000;
const SCREEN_SPI: u32 = 0x4001_C000;
const CHIP_SPI: u32 = 0x4005_8000;
const SCAN_TIMER: u32 = 0x4000_6000;
const UART: u32 = 0x4005_4000;
const USB: u32 = 0x4005_C000;
const FMC: u32 = 0x4006_2000;
/// One UART byte: 10 bits at 115,385 baud.
const UART_BYTE: u64 = 4160;
/// The scan timer's 256 steps of 0.5 us.
const SCAN: u64 = 6144;

pub const IRQ_USB: u32 = 1;
const IRQ_SCREEN: u32 = 6;
const IRQ_UART: u32 = 8;
const IRQ_SCAN: u32 = 19;
/// Port 0, 1 and 3 edges; armed for waking up.
const IRQ_PINS: [u32; 3] = [31, 30, 28];

/// The screen backlight, P0.16: high is on (the firmware sets it after
/// turning the display on).
const BACKLIGHT: u32 = 16;
/// How often the battery is looked at.
const POWER: u64 = HZ / 10;
/// Row inputs: port and pin.
const ROWS: [(u32, u32); 6] = [(P1, 14), (P1, 15), (P1, 19), (P3, 19), (P0, 19), (P0, 18)];

#[derive(Default)]
struct Uart {
    /// The byte on the wire, and when it is out.
    shift: Option<(u8, u64)>,
    hold: Option<u8>,
    empty_irq: bool,
    done_irq: bool,
    frame: Vec<u8>,
    rx: VecDeque<u8>,
    rx_at: u64,
    rx_byte: Option<u8>,
}

pub struct Board {
    pub now: u64,
    /// The earliest cycle at which something here happens.
    pub next: u64,
    pub flash: Vec<u8>,
    /// Counts erases and writes of it.
    pub flash_writes: u64,
    pub ram: Vec<u8>,
    regs: Regs,
    pub lcd: Lcd,
    pub chip: FlashChip,
    pub i2c: I2c,
    pub matrix: Matrix,
    pub leds: Leds,
    power_at: u64,
    enabled: u32,
    pending: u32,
    pub tick_pending: bool,
    tick_at: u64,
    tick_seen: bool,
    scan_at: u64,
    dma: Option<(u64, usize, usize)>,
    second_at: u64,
    uart: Uart,
    /// Frames the firmware sent to the radio module.
    pub radio: Vec<Vec<u8>>,
    radio_later: Option<(u64, [u8; 3])>,
    pub usb_ram: [u8; 512],
    pub usb_status: u32,
    /// Endpoint 0 to 6 control.
    pub usb_ep: [u32; 7],
}

/// Plain registers: the first 256 bytes of every 8 KB block, and the
/// processor's own at 0xE000E000.
struct Regs(Vec<u32>);

impl Default for Regs {
    fn default() -> Self {
        Self(vec![0; 65 * 64])
    }
}

impl Regs {
    #[inline]
    fn at(a: u32) -> usize {
        let block = if a >> 28 == 4 { a >> 13 & 63 } else { 64 };
        (block << 6 | a >> 2 & 63) as usize
    }

    #[inline]
    fn get(&self, a: u32) -> u32 {
        self.0[Self::at(a)]
    }

    fn slot(&mut self, a: u32) -> &mut u32 {
        &mut self.0[Self::at(a)]
    }

    fn insert(&mut self, a: u32, v: u32) {
        *self.slot(a) = v;
    }
}

const NEVER: u64 = u64::MAX;

impl Board {
    pub fn new(flash: Vec<u8>) -> Self {
        Self {
            now: 0,
            next: 0,
            flash,
            flash_writes: 0,
            ram: vec![0; RAM],
            regs: Regs::default(),
            lcd: Lcd::default(),
            chip: pictures::chip(),
            i2c: I2c::default(),
            matrix: Matrix::default(),
            leds: Leds::default(),
            power_at: POWER,
            enabled: 0,
            pending: 0,
            tick_pending: false,
            tick_at: NEVER,
            tick_seen: false,
            scan_at: NEVER,
            dma: None,
            second_at: HZ,
            uart: Uart::default(),
            radio: Vec::new(),
            radio_later: None,
            usb_ram: [0; 512],
            usb_status: 0,
            usb_ep: [0; 7],
        }
    }

    pub fn ram8(&self, a: usize) -> u8 {
        self.ram[a]
    }

    pub fn ram16(&self, a: usize) -> u16 {
        u16::from_le_bytes([self.ram[a], self.ram[a + 1]])
    }

    pub fn usb_pull_up(&self) -> bool {
        self.reg(USB + 0x10) >> 29 & 1 != 0
    }

    pub fn backlight(&self) -> bool {
        self.pin(P0, BACKLIGHT)
    }

    fn power_step(&mut self) {
        self.power_at += POWER;
        let load = Load {
            // The firmware stops the system timer before it sleeps.
            asleep: self.tick_at == NEVER,
            led_duty: self.leds.total(self.now),
            backlight: self.backlight(),
            link: self.ram[0xDE],
        };
        self.i2c.power.step(POWER as f64 / HZ as f64, load);
        if self.i2c.power.off {
            // Nothing is lit or shown without power.
            self.leds = Leds::default();
            self.lcd.lose_power();
            *self.regs.slot(P0) &= !(1 << BACKLIGHT);
        }
    }

    /// Time passing with the battery empty: only the charger and the clock
    /// chip (assumed to have power still) carry on.
    pub fn run_off(&mut self, end: u64) {
        while self.second_at <= end {
            self.second_at += HZ;
            self.i2c.time.tick();
        }
        self.now = self.now.max(end);
    }

    fn reg(&self, a: u32) -> u32 {
        self.regs.get(a)
    }

    pub fn set_pending(&mut self, irq: u32) {
        self.pending |= 1 << irq;
    }

    /// The exception to take now, if any.
    pub fn take_exception(&mut self) -> Option<u32> {
        if std::mem::take(&mut self.tick_pending) {
            return Some(15);
        }
        let ready = self.pending & self.enabled;
        if ready == 0 {
            return None;
        }
        let n = ready.trailing_zeros();
        self.pending &= !(1 << n);
        Some(16 + n)
    }

    #[inline(always)]
    pub fn exception_waits(&self) -> bool {
        self.tick_pending || self.pending & self.enabled != 0
    }

    /// Keys changed: an edge on the row inputs can wake the processor.
    pub fn keys_changed(&mut self) {
        for i in IRQ_PINS {
            self.set_pending(i);
        }
    }

    /// Does what is due and works out when to look again.
    pub fn events(&mut self) {
        let now = self.now;
        if now >= self.tick_at {
            self.tick_pending = true;
            self.tick_seen = true;
            self.tick_at += u64::from(self.reg(0xE000_E014)) + 1;
        }
        if now >= self.scan_at {
            self.scan_at = NEVER;
            self.regs.insert(SCAN_TIMER + 0xA8, 1);
            self.set_pending(IRQ_SCAN);
        }
        if now >= self.second_at {
            self.second_at += HZ;
            self.i2c.time.tick();
        }
        if now >= self.power_at {
            self.power_step();
        }
        if self.dma.is_some_and(|d| now >= d.0) {
            self.picture_done();
        }
        self.uart_events();
        self.next = [
            self.tick_at,
            self.scan_at,
            self.second_at,
            self.power_at,
            self.dma.map_or(NEVER, |d| d.0),
            self.uart.shift.map_or(NEVER, |s| s.1),
            if self.uart.rx.is_empty() {
                NEVER
            } else {
                self.uart.rx_at.max(now + 1)
            },
            self.radio_later.map_or(NEVER, |r| r.0),
        ]
        .into_iter()
        .min()
        .unwrap_or(NEVER);
    }

    fn uart_events(&mut self) {
        let now = self.now;
        if let Some((b, _)) = self.uart.shift.filter(|s| now >= s.1) {
            self.uart.frame.push(b);
            self.uart.shift = None;
            if let Some(h) = self.uart.hold.take() {
                self.uart.shift = Some((h, now + UART_BYTE));
                self.uart.empty_irq = true;
            } else {
                self.uart.done_irq = true;
                let f = std::mem::take(&mut self.uart.frame);
                self.radio_frame(f);
            }
            self.set_pending(IRQ_UART);
        }
        if self.radio_later.is_some_and(|r| now >= r.0) {
            if let Some((_, f)) = self.radio_later.take() {
                self.uart.rx.extend(f);
                self.uart.rx_at = self.uart.rx_at.max(now);
            }
        }
        if self.uart.rx_byte.is_none() && now >= self.uart.rx_at {
            if let Some(b) = self.uart.rx.pop_front() {
                self.uart.rx_byte = Some(b);
                // A pause after each three-byte frame, so it is seen as one.
                let gap = if self.uart.rx.len().is_multiple_of(3) {
                    24
                } else {
                    1
                };
                self.uart.rx_at = now + gap * UART_BYTE;
                self.set_pending(IRQ_UART);
            }
        }
    }

    /// The radio module: acknowledges, and links up when told to.
    fn radio_frame(&mut self, f: Vec<u8>) {
        if f == [0x61, 0x0D, 0x0A] {
            return;
        }
        self.uart.rx.extend([0x61, 0x0D, 0x0A]);
        self.uart.rx_at = self.now + 14_000;
        if let [0xA6, 0x30..=0x35, ..] = f[..] {
            self.radio_later = Some((self.now + HZ, [0x5B, 0x32, 0x8D]));
        }
        self.radio.push(f);
        if self.radio.len() > 64 {
            self.radio.remove(0);
        }
    }

    /// The end of a picture sent from the flash chip straight to the screen.
    fn picture_done(&mut self) {
        let Some((_, from, len)) = self.dma.take() else {
            return;
        };
        let end = (from + len).min(self.chip.mem.len());
        let src = &self.chip.mem[from.min(end)..end];
        if src.iter().all(|b| *b == 0xFF) {
            let (_, _, w, h) = self.lcd.window();
            for v in pictures::stand_in(&self.flash, from, w, h) {
                self.lcd.data((v >> 8) as u8);
                self.lcd.data(v as u8);
            }
        } else {
            // Pixels are stored low byte first and shown high byte first.
            for p in src.as_chunks::<2>().0 {
                self.lcd.data(p[1]);
                self.lcd.data(p[0]);
            }
        }
        // The enable bit drops by itself, so the firmware's next
        // read-modify-write of the register starts nothing.
        *self.regs.slot(SCREEN_SPI + 0x24) &= !1;
        *self.regs.slot(SCREEN_SPI + 0x14) |= 0x20;
        self.set_pending(IRQ_SCREEN);
    }

    fn port_in(&self, port: u32) -> u32 {
        let mut v = self.reg(port);
        let driven = |p: u32, bit: u32| self.pin(p, bit) && self.reg(p + 4) >> bit & 1 != 0;
        if ROWS.iter().any(|r| r.0 == port) {
            let high = self.matrix.rows(self.now, driven);
            for (r, (p, bit)) in ROWS.iter().enumerate() {
                if *p == port {
                    v = v & !(1 << bit) | u32::from(high >> r & 1) << bit;
                }
            }
        }
        if port == P0 && self.reg(P0 + 4) >> 15 & 1 == 0 {
            v = v & !(1 << 15) | (self.i2c.data() as u32) << 15;
        }
        if port == P1 {
            let (cable, full) = self.i2c.power.pins();
            v = v & !(3 << 16) | u32::from(full) << 16 | u32::from(cable) << 17;
        }
        v
    }

    fn port_changed(&mut self, port: u32, old: u32) {
        let rose = self.reg(port) & !old & leds::row_mask(port);
        if rose != 0 {
            let regs = &self.regs;
            self.leds.rows_on(port, rose, self.now, |a| regs.get(a));
        }
        if port != P0 {
            return;
        }
        let v = self.reg(P0);
        if (old ^ v) >> BACKLIGHT & 1 != 0 {
            self.lcd.generation += 1;
        }
        match (old >> 13 & 1, v >> 13 & 1) {
            (1, 0) => self.chip.select(),
            (0, 1) => self.chip.deselect(),
            _ => {}
        }
        self.i2c_wires();
    }

    fn i2c_wires(&mut self) {
        let (v, out) = (self.reg(P0), self.reg(P0 + 4));
        let wire = |b: u32| out >> b & 1 == 0 || v >> b & 1 != 0;
        self.i2c.wires(wire(14), wire(15));
    }

    fn pin(&self, port: u32, bit: u32) -> bool {
        self.reg(port) >> bit & 1 != 0
    }

    fn io_read(&mut self, a: u32) -> u32 {
        match a {
            _ if (P0..P3 + 0x2000).contains(&a) => match a & 0x1FFF {
                0 => self.port_in(a),
                0x24 | 0x28 => 0,
                _ => self.reg(a),
            },
            0xE000_E010 => self.reg(a) & 7 | (std::mem::take(&mut self.tick_seen) as u32) << 16,
            0xE000_E100 | 0xE000_E180 => self.enabled,
            // Not busy, room to send.
            0x4001_C00C | 0x4005_800C => 6,
            // The clocks are always ready.
            0x4006_0008 => u32::MAX,
            0x4006_000C => (self.reg(a) & 7) << 4,
            _ if a == FMC + 4 => 0,
            _ if a == UART => self.uart.rx_byte.take().map_or(0, u32::from),
            _ if a == UART + 8 => {
                // Why it interrupts: received, may send the next, all sent.
                if self.uart.rx_byte.is_some() {
                    4
                } else if std::mem::take(&mut self.uart.empty_irq) {
                    2
                } else if std::mem::take(&mut self.uart.done_irq) {
                    14
                } else {
                    1
                }
            }
            _ if a == UART + 0x14 => {
                let u = &self.uart;
                u.rx_byte.is_some() as u32
                    | (u.hold.is_none() as u32) << 5
                    | ((u.hold.is_none() && u.shift.is_none()) as u32) << 6
            }
            _ if a == USB + 4 => self.usb_status,
            _ if a == USB + 0x80 || a == USB + 0x8C => 0,
            _ if (USB + 0x18..USB + 0x34).contains(&a) => {
                self.usb_ep[((a - USB - 0x18) / 4) as usize]
            }
            _ => self.reg(a),
        }
    }

    fn io_write(&mut self, a: u32, v: u32) {
        if (P0..P3 + 0x2000).contains(&a) {
            let port = a & !0x1FFF;
            let old = self.reg(port);
            match a - port {
                0 => self.regs.insert(port, v),
                0x24 => self.regs.insert(port, old | v),
                0x28 => self.regs.insert(port, old & !v),
                _ => self.regs.insert(a, v),
            };
            self.port_changed(port, old);
            return;
        }
        match a {
            // Set/clear registers: not stored.
            0xE000_E100 => self.enabled |= v,
            0xE000_E180 => self.enabled &= !v,
            0xE000_E280 => self.pending &= !v,
            // Priorities and system control share no slot with the timer.
            _ if a > 0xE000_E100 => {}
            0xE000_E010 => {
                self.regs.insert(a, v);
                self.tick_at = if v & 1 != 0 {
                    self.now + u64::from(self.reg(0xE000_E014)) + 1
                } else {
                    NEVER
                };
                self.next = 0;
            }
            0x4001_C01C => {
                if !self.pin(P1, 8) {
                    if self.pin(P3, 14) {
                        self.lcd.data(v as u8);
                    } else {
                        self.lcd.command(v as u8);
                    }
                }
            }
            0x4001_C018 | 0x4005_8018 => {
                // Clears the flags at +0x14.
                *self.regs.slot(a - 4) &= !v;
            }
            0x4001_C024 => {
                self.regs.insert(a, v);
                if v & 1 != 0 {
                    let len = self.reg(SCREEN_SPI + 0x28) as usize;
                    let from = self.chip.read_from().unwrap_or(0);
                    // 24 MHz: 16 processor cycles for a byte.
                    self.dma = Some((self.now + 16 * len as u64, from, len));
                    self.next = 0;
                }
            }
            _ if a == CHIP_SPI + 0x1C => {
                let r = self.chip.transfer(v as u8);
                self.regs.insert(a, u32::from(r));
            }
            _ if a == SCAN_TIMER => {
                self.regs.insert(a, v & !2);
                self.scan_at = if v & 1 != 0 { self.now + SCAN } else { NEVER };
                self.next = self.next.min(self.scan_at);
            }
            _ if a == SCAN_TIMER + 0xAC => {
                *self.regs.slot(SCAN_TIMER + 0xA8) &= !v;
            }
            // Reset bits of the other timers clear themselves.
            0x4000_0000 | 0x4000_2000 | 0x4000_4000 | 0x4000_A000 => {
                self.regs.insert(a, v & !2);
            }
            _ if a == UART && self.reg(UART + 0xC) & 0x80 == 0 => {
                if self.uart.shift.is_none() {
                    self.uart.shift = Some((v as u8, self.now + UART_BYTE));
                    self.uart.empty_irq = true;
                    self.set_pending(IRQ_UART);
                } else {
                    self.uart.hold = Some(v as u8);
                }
                self.next = 0;
            }
            _ if (FMC..FMC + 0x20).contains(&a) => self.internal_flash(a - FMC, v),
            _ if a == USB + 8 => self.usb_status &= !v,
            _ if (USB + 0x18..USB + 0x34).contains(&a) => {
                self.usb_ep[((a - USB - 0x18) / 4) as usize] = v;
            }
            _ if a == USB + 0x80 || a == USB + 0x8C => {
                let at = (self.reg(a - 8) & 0x1FC) as usize;
                let word = &mut self.usb_ram[at..at + 4];
                if v & 1 != 0 {
                    let w = self.regs.get(a - 4);
                    word.copy_from_slice(&w.to_le_bytes());
                } else if v & 2 != 0 {
                    let w = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
                    self.regs.insert(a - 4, w);
                }
            }
            _ => {
                self.regs.insert(a, v);
            }
        }
    }

    /// The controller of the processor's own flash: words and 1 KB pages.
    fn internal_flash(&mut self, reg: u32, v: u32) {
        let at = self.reg(FMC + 0x10) as usize;
        self.flash_writes += u64::from(reg == 0x0C || reg == 8);
        match reg {
            0x0C => {
                if let Some(w) = self.flash.get_mut(at & !3..(at & !3) + 4) {
                    for (b, n) in w.iter_mut().zip(v.to_le_bytes()) {
                        *b &= n;
                    }
                }
                self.regs.insert(FMC + 0x10, at as u32 + 4);
            }
            8 => {
                self.regs.insert(FMC + 8, v);
                if v & 0x42 == 0x42 {
                    if let Some(p) = self.flash.get_mut(at & !0x3FF..(at & !0x3FF) + 0x400) {
                        p.fill(0xFF);
                    }
                }
            }
            _ => {
                self.regs.insert(FMC + reg, v);
            }
        }
    }
}

impl Bus for Board {
    #[inline(always)]
    fn fetch(&self, a: u32) -> Option<u16> {
        let a = a as usize;
        let b = self.flash.get(a..a + 2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    #[inline(always)]
    fn read(&mut self, a: u32, size: u32) -> Option<u32> {
        let i = a as usize;
        let mem = if i < FLASH {
            &self.flash[i..]
        } else if a >> 14 == 0x2000_0000 >> 14 {
            &self.ram[i & (RAM - 1)..]
        } else if a >> 28 == 4 || a >> 12 == 0xE000E {
            let v = self.io_read(a & !3) >> (8 * (a & 3));
            return Some(v & (u32::MAX >> (32 - 8 * size)));
        } else {
            return None;
        };
        Some(match size {
            1 => u32::from(mem[0]),
            2 => u32::from(u16::from_le_bytes([mem[0], mem[1]])),
            _ => u32::from_le_bytes([mem[0], mem[1], mem[2], mem[3]]),
        })
    }

    #[inline(always)]
    fn write(&mut self, a: u32, size: u32, v: u32) -> Option<()> {
        if a >> 14 == 0x2000_0000 >> 14 {
            let i = a as usize & (RAM - 1);
            self.ram[i..i + size as usize].copy_from_slice(&v.to_le_bytes()[..size as usize]);
            Some(())
        } else if a >> 28 == 4 || a >> 12 == 0xE000E {
            self.io_write(a & !3, v << (8 * (a & 3)));
            Some(())
        } else {
            None
        }
    }
}
