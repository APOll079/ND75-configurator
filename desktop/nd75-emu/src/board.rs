//! The microcontroller's memory and peripherals, as far as firmware V1.03
//! uses them.

use crate::cpu::{Bus, HARD_FAULT, NMI, PENDSV, SVCALL, SYSTICK};
use crate::devices::{FlashChip, I2c, Lcd};
use crate::leds::{self, Leds};
use crate::matrix::Matrix;
use crate::pictures;
use crate::power::Load;
use crate::radio::Radio;
use crate::storage::{Armed, Fmc};
use crate::usb;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const FLASH: usize = 0x4_0000;
const RAM: usize = 0x4000;
/// The processor clock.
pub const HZ: u64 = 48_000_000;

const P0: u32 = 0x4004_4000;
const P1: u32 = 0x4004_6000;
const P3: u32 = 0x4004_A000;
/// Where a picture sent over USB is kept: its frame count, then the frames.
const USER_PICTURE: usize = 0x74_0000;
const SCREEN_SPI: u32 = 0x4001_C000;
const CHIP_SPI: u32 = 0x4005_8000;
const WDT: u32 = 0x4001_0000;
const UART: u32 = 0x4005_4000;
const USB: u32 = 0x4005_C000;
const FMC: u32 = 0x4006_2000;
/// One UART byte: 10 bits at 115,385 baud.
const UART_BYTE: u64 = 4160;
/// Quiet between two frames to the MCU, which ends one after 1 ms.
const UART_GAP: u64 = 24 * UART_BYTE;
/// The internal slow clock that drives the watchdog. Assumed: the manual says
/// "about 32 kHz" and the firmware itself counts on 32,000.
const ILRC: u64 = 32_000;
/// The watchdog's count at reset. Assumed; the firmware writes its own.
const WDT_TC_RESET: u32 = 0xFF;
/// Where the CT16 timers are: B0 to B5.
const TIMERS: u32 = 0x4000_0000;
/// CPUID of a Cortex-M0 r0p0.
const CPUID: u32 = 0x410C_C200;

pub const IRQ_USB: u32 = 1;
const IRQ_SCREEN: u32 = 6;
const IRQ_UART: u32 = 8;
/// Timer B0's interrupt; B1 to B5 follow. B3 (IRQ19) scans the keys.
const IRQ_TIMER: u32 = 16;
const IRQ_WDT: u32 = 25;
/// Exceptions that can't be disabled, as bits of `enabled`.
const ALWAYS: u64 = 1 << NMI | 1 << HARD_FAULT | 1 << SVCALL | 1 << PENDSV | 1 << SYSTICK;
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
    /// No new frame starts before this.
    idle_at: u64,
}

/// Why the chip started again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetReason {
    /// The firmware asked for it (AIRCR.SYSRESETREQ).
    SystemReset,
    /// The watchdog ran out: the firmware stopped feeding it.
    Watchdog,
}

/// A use of a peripheral register that the emulator only stores, with no
/// behaviour behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub address: u32,
    pub write: bool,
    /// The instruction that last did it.
    pub pc: u32,
    /// The value it last wrote, 0 for a read.
    pub value: u32,
    pub count: u64,
}

/// A CT16 timer, as far as its match register 0.
#[derive(Clone, Copy, Default)]
struct Timer {
    ctrl: u32,
    pre: u32,
    mctrl: u32,
    mr0: u32,
    ris: u32,
    /// The count when it was last started or written, and when that was.
    tc: u32,
    since: u64,
}

impl Timer {
    fn tick(&self) -> u64 {
        u64::from(self.pre) + 1
    }

    /// Ticks in one round: it starts over after MR0 if MCTRL says so.
    fn round(&self) -> u32 {
        if self.mctrl & 2 != 0 {
            self.mr0 + 1
        } else {
            0x1_0000
        }
    }

    fn count(&self, now: u64) -> u32 {
        if self.ctrl & 1 == 0 {
            return self.tc;
        }
        let t = (now - self.since) / self.tick();
        ((u64::from(self.tc) + t) % u64::from(self.round())) as u32
    }

    /// Brings `tc` up to now, so its settings can change.
    fn settle(&mut self, now: u64) {
        self.tc = self.count(now);
        self.since = now;
    }

    /// When the match interrupt is next raised.
    fn due(&self) -> u64 {
        if self.ctrl & 1 == 0 || self.mctrl & 1 == 0 {
            return NEVER;
        }
        let round = self.round();
        let left = if self.tc <= self.mr0 {
            self.mr0 + 1 - self.tc
        } else {
            round.wrapping_sub(self.tc).wrapping_add(self.mr0 + 1)
        };
        self.since + u64::from(left) * self.tick()
    }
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
    /// Every picture asked of that chip: where from, width and height.
    pub asked: BTreeSet<(usize, usize, usize)>,
    pub i2c: I2c,
    pub matrix: Matrix,
    pub leds: Leds,
    power_at: u64,
    /// One bit for each exception number; IRQ0 is bit 16.
    enabled: u64,
    pending: u64,
    /// NVIC_IPR0 to 7, SHPR2 and SHPR3.
    ipr: [u32; 8],
    shpr: [u32; 2],
    scr: u32,
    ipsr: u32,
    /// SysTick: CSR, the reload value, when it next reaches 0, its count while
    /// stopped, and COUNTFLAG.
    tick_csr: u32,
    tick_load: u32,
    tick_at: u64,
    tick_held: u32,
    tick_seen: bool,
    timers: [Timer; 6],
    timer_at: [u64; 6],
    wdt_cfg: u32,
    wdt_tc: u32,
    wdt_at: u64,
    /// A reset that is due; the run loop carries it out.
    pub reset: Option<ResetReason>,
    /// The instruction now using a peripheral register.
    pc: u32,
    unmodeled: BTreeMap<(u32, bool), Access>,
    dma: Option<(u64, usize, usize)>,
    second_at: u64,
    uart: Uart,
    pub radio: Radio,
    /// In deep sleep the UART has no clock: what arrives is lost.
    pub sleeping: bool,
    pub usb_ram: [u8; 512],
    pub usb_status: u32,
    /// Endpoint 0 to 6 control.
    pub usb_ep: [u32; 7],
    /// The bus is idle: the suspend status reads as set.
    pub usb_suspended: bool,
    /// The firmware drove the bus to wake the computer.
    pub usb_wake: bool,
    pub(crate) fmc: Fmc,
    /// A power cut that is waiting.
    pub(crate) cut: Armed,
    /// The power has gone; [`crate::Emu`] starts the board again.
    pub(crate) dead: bool,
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

/// Registers where storing the value is all that is needed: V1.03 sets them
/// and nothing here depends on what they do (names from the SN32F290 manual,
/// see docs/SN32F290_MANUAL_CHECK.md).
fn stored(a: u32) -> bool {
    let at = a & 0x1FFF;
    match a & !0x1FFF {
        // GPIO: mode, pull-ups, pin interrupts and the one at +0x30. The wake
        // edges are taken to be armed.
        P0 | P1 | 0x4004_8000 | P3 => matches!(at, 0x04..=0x20 | 0x30),
        // SPI0 and SPI1 set-up.
        SCREEN_SPI | CHIP_SPI => at <= 0x2C,
        // UART2 baud rate, format and interrupt enables.
        UART => at <= 0x34,
        // USB set-up. The buffer offsets (+0x48..0x5C) are taken to be
        // 0x40 bytes for each endpoint, as V1.03 sets them.
        USB => at <= 0x7C || matches!(at, 0x84 | 0x88),
        // LCD block, pin assignment (PFPA), clock enables, power mode.
        0x4003_4000 => at == 0,
        0x4004_2000 => at <= 0x24,
        0x4005_E000 => at == 0,
        0x4003_2000 => at == 0x40,
        // Flash controller: internal_flash() keeps these.
        FMC => at <= 0x10,
        // Clock sources and the supply noise detector, which never sees noise.
        // The clock itself is taken to be 48 MHz throughout.
        0x4006_0000 => matches!(at, 0x00..=0x10 | 0x24..=0x2C),
        _ => false,
    }
}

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
            asked: BTreeSet::new(),
            i2c: I2c::default(),
            matrix: Matrix::default(),
            leds: Leds::default(),
            power_at: POWER,
            enabled: ALWAYS,
            pending: 0,
            ipr: [0; 8],
            shpr: [0; 2],
            scr: 0,
            ipsr: 0,
            tick_csr: 0,
            tick_load: 0,
            tick_at: NEVER,
            tick_held: 0,
            tick_seen: false,
            timers: [Timer::default(); 6],
            timer_at: [NEVER; 6],
            wdt_cfg: 0,
            wdt_tc: WDT_TC_RESET,
            wdt_at: NEVER,
            reset: None,
            pc: 0,
            unmodeled: BTreeMap::new(),
            dma: None,
            second_at: HZ,
            uart: Uart::default(),
            radio: Radio::default(),
            sleeping: false,
            usb_ram: [0; 512],
            usb_status: 0,
            usb_ep: [0; 7],
            usb_suspended: false,
            usb_wake: false,
            fmc: Fmc::default(),
            cut: None,
            dead: false,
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
            self.power_off();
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

    pub fn usb_address(&self) -> u8 {
        self.reg(USB + 0x0C) as u8 & 0x7F
    }

    fn reg(&self, a: u32) -> u32 {
        self.regs.get(a)
    }

    pub fn set_pending(&mut self, irq: u32) {
        self.pending |= 1 << (16 + irq);
    }

    #[inline(always)]
    pub fn exception_waits(&self) -> bool {
        self.pending & self.enabled != 0
    }

    /// The reset that SYSRESETREQ and the watchdog cause: the processor and
    /// its registers start over. Memory, the other chips and the time go on.
    pub fn reset_chip(&mut self) {
        self.stop_flash();
        let mut b = Board::new(std::mem::take(&mut self.flash));
        b.now = self.now;
        b.next = self.now;
        b.flash_writes = self.flash_writes;
        b.ram = std::mem::take(&mut self.ram);
        b.lcd = std::mem::take(&mut self.lcd);
        self.chip.deselect(self.now, &mut self.cut);
        b.cut = self.cut;
        b.dead = self.dead;
        b.chip = std::mem::take(&mut self.chip);
        b.asked = std::mem::take(&mut self.asked);
        b.i2c = std::mem::take(&mut self.i2c);
        b.matrix = std::mem::take(&mut self.matrix);
        b.power_at = self.power_at;
        b.usb_suspended = self.usb_suspended;
        b.second_at = self.second_at;
        b.radio = std::mem::take(&mut self.radio);
        b.unmodeled = std::mem::take(&mut self.unmodeled);
        *self = b;
    }

    /// The watchdog is counting, so a hung processor gets reset.
    pub fn watchdog_running(&self) -> bool {
        self.wdt_at != NEVER
    }

    /// Registers used that have no behaviour here, by address.
    pub fn unmodeled(&self) -> impl Iterator<Item = &Access> {
        self.unmodeled.values()
    }

    #[cold]
    fn note(&mut self, address: u32, write: bool, value: u32) {
        let pc = self.pc;
        let e = self.unmodeled.entry((address, write)).or_insert(Access {
            address,
            write,
            pc,
            value,
            count: 0,
        });
        (e.pc, e.value, e.count) = (pc, value, e.count + 1);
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
            self.tick_seen = true;
            if self.tick_csr & 2 != 0 {
                self.pending |= 1 << SYSTICK;
            }
            self.tick_at += u64::from(self.tick_load) + 1;
        }
        for i in 0..6 {
            if now >= self.timer_at[i] {
                self.timers[i].ris |= 1;
                self.set_pending(IRQ_TIMER + i as u32);
                // Counting goes on from the match, not from when it was seen.
                let at = self.timer_at[i];
                let t = &mut self.timers[i];
                t.tc = if t.mctrl & 2 != 0 { 0 } else { t.mr0 + 1 };
                t.since = at;
                if t.mctrl & 4 != 0 {
                    t.ctrl &= !1;
                }
                self.timer_at[i] = t.due().max(now + 1);
            }
        }
        if now >= self.wdt_at {
            if self.wdt_cfg & 2 != 0 {
                self.wdt_cfg |= 4;
                self.set_pending(IRQ_WDT);
                self.wdt_at += self.wdt_period();
            } else {
                self.wdt_at = NEVER;
                self.reset = Some(ResetReason::Watchdog);
            }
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
        self.storage_events();
        self.next = [
            self.tick_at,
            self.timer_at.into_iter().min().unwrap_or(NEVER),
            self.wdt_at,
            self.second_at,
            self.power_at,
            self.dma.map_or(NEVER, |d| d.0),
            self.uart.shift.map_or(NEVER, |s| s.1),
            if self.uart.rx.is_empty() {
                self.radio.next_frame().max(self.uart.idle_at).max(now + 1)
            } else {
                self.uart.rx_at.max(now + 1)
            },
            self.radio.next_timer().max(now + 1),
            self.fmc.op.as_ref().map_or(NEVER, |o| o.until()),
            self.chip.op.as_ref().map_or(NEVER, |o| o.until()),
        ]
        .into_iter()
        .min()
        .unwrap_or(NEVER);
    }

    /// Erases and writes whose time is up.
    fn storage_events(&mut self) {
        if let Some(op) = self.fmc.op.take_if(|o| self.now >= o.until()) {
            op.finish(&mut self.flash);
            self.flash_writes += 1;
            self.dead |= op.cut;
        }
        self.dead |= self.chip.finish(self.now);
    }

    /// The processor stands still: its flash is busy, or the power has gone.
    pub(crate) fn halted(&self) -> bool {
        self.dead || self.fmc.op.is_some()
    }

    /// The power goes: what is being written is left half done.
    pub(crate) fn power_off(&mut self) {
        self.stop_flash();
        self.chip.power_off(self.now);
    }

    fn stop_flash(&mut self) {
        if let Some(op) = self.fmc.op.take() {
            op.interrupt(&mut self.flash, self.now);
            self.flash_writes += 1;
        }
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
                self.radio.mcu_frame(now, f);
            }
            self.set_pending(IRQ_UART);
        }
        self.radio.tick(now);
        if self.uart.rx.is_empty() && now >= self.uart.idle_at {
            if let Some(f) = self.radio.take_due(now) {
                self.uart.rx.extend(f);
                self.uart.rx_at = now;
            }
        }
        if self.uart.rx_byte.is_none() && now >= self.uart.rx_at {
            if let Some(b) = self.uart.rx.pop_front() {
                self.uart.rx_at = now + UART_BYTE;
                if self.uart.rx.is_empty() {
                    self.uart.idle_at = now + UART_GAP;
                }
                if !self.sleeping {
                    self.uart.rx_byte = Some(b);
                    self.set_pending(IRQ_UART);
                }
            }
        }
    }

    /// The end of a picture sent from the flash chip straight to the screen.
    fn picture_done(&mut self) {
        let Some((_, from, len)) = self.dma.take() else {
            return;
        };
        let (_, _, w, h) = self.lcd.window();
        self.asked.insert((from, w, h));
        let end = (from + len).min(self.chip.mem.len());
        let src = &self.chip.mem[from.min(end)..end];
        // White is a picture too once the keyboard has been sent one.
        let sent = from >= USER_PICTURE && self.chip.mem[USER_PICTURE] != 0xFF;
        if !sent && src.iter().all(|b| *b == 0xFF) {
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
            (0, 1) => {
                self.chip.deselect(self.now, &mut self.cut);
                self.next = 0;
            }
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

    fn wdt_period(&self) -> u64 {
        // (TC + 1) x 128 cycles of the slow clock (WDT_PCLK prescaler 1).
        u64::from(self.wdt_tc + 1) * 128 * HZ / ILRC
    }

    fn priority_of(&self, num: u32) -> i32 {
        let level = |v: u32, byte: u32| ((v >> (byte * 8 + 6) & 3) * 64) as i32;
        match num {
            NMI => -2,
            HARD_FAULT => -1,
            SVCALL => level(self.shpr[0], 3),
            PENDSV => level(self.shpr[1], 2),
            SYSTICK => level(self.shpr[1], 3),
            16.. => level(self.ipr[(num as usize - 16) / 4 % 8], num % 4),
            _ => 0,
        }
    }

    /// NVIC, SysTick and system control block (ARMv6-M).
    fn system_read(&mut self, a: u32) -> u32 {
        match a {
            0xE000_E010 => {
                self.tick_csr & 3 | 4 | (std::mem::take(&mut self.tick_seen) as u32) << 16
            }
            0xE000_E014 => self.tick_load,
            0xE000_E018 => match self.tick_at {
                NEVER => self.tick_held,
                at => (at.saturating_sub(self.now) % (u64::from(self.tick_load) + 1)) as u32,
            },
            // As the manual gives it for this chip.
            0xE000_E01C => 0x000A_71FF,
            0xE000_E100 | 0xE000_E180 => (self.enabled >> 16) as u32,
            0xE000_E200 | 0xE000_E280 => (self.pending >> 16) as u32,
            0xE000_E400..=0xE000_E41C => self.ipr[(a as usize >> 2) & 7],
            0xE000_ED00 => CPUID,
            0xE000_ED04 => {
                let next = Bus::pending(self).map_or(0, |p| p.0);
                let bit = |n: u32| (self.pending >> n & 1) as u32;
                self.ipsr
                    | next << 12
                    | ((self.pending >> 16 != 0) as u32) << 22
                    | bit(SYSTICK) << 26
                    | bit(PENDSV) << 28
                    | bit(NMI) << 31
            }
            0xE000_ED0C => 0xFA05_0000,
            0xE000_ED10 => self.scr,
            // Unaligned accesses trap, stacks are 8 byte aligned.
            0xE000_ED14 => 0x208,
            0xE000_ED1C => self.shpr[0],
            0xE000_ED20 => self.shpr[1],
            0xE000_ED24 => ((self.pending >> SVCALL & 1) as u32) << 15,
            _ => {
                self.note(a, false, 0);
                0
            }
        }
    }

    fn system_write(&mut self, a: u32, v: u32) {
        match a {
            0xE000_E010 => {
                let was = self.tick_csr & 1;
                self.tick_csr = v & 7;
                if v & 1 != 0 && was == 0 {
                    let left = match self.tick_held {
                        0 => u64::from(self.tick_load) + 1,
                        n => u64::from(n),
                    };
                    // With a reload of 0 it never counts.
                    if self.tick_load != 0 {
                        self.tick_at = self.now + left;
                    }
                } else if v & 1 == 0 && was != 0 {
                    self.tick_held = self.system_read(0xE000_E018);
                    self.tick_at = NEVER;
                }
            }
            0xE000_E014 => self.tick_load = v & 0xFF_FFFF,
            0xE000_E018 => {
                // Any write clears the count and COUNTFLAG.
                self.tick_held = 0;
                self.tick_seen = false;
                if self.tick_csr & 1 != 0 && self.tick_load != 0 {
                    self.tick_at = self.now + u64::from(self.tick_load) + 1;
                }
            }
            0xE000_E100 => self.enabled |= u64::from(v) << 16,
            0xE000_E180 => self.enabled &= !(u64::from(v) << 16),
            0xE000_E200 => self.pending |= u64::from(v) << 16,
            0xE000_E280 => self.pending &= !(u64::from(v) << 16),
            // Two priority bits in each byte.
            0xE000_E400..=0xE000_E41C => self.ipr[(a as usize >> 2) & 7] = v & 0xC0C0_C0C0,
            0xE000_ED04 => {
                for (bit, num) in [(31, NMI), (28, PENDSV), (26, SYSTICK)] {
                    if v >> bit & 1 != 0 {
                        self.pending |= 1 << num;
                    }
                }
                for (bit, num) in [(27, PENDSV), (25, SYSTICK)] {
                    if v >> bit & 1 != 0 {
                        self.pending &= !(1 << num);
                    }
                }
            }
            0xE000_ED0C => {
                if v >> 16 == 0x05FA && v & 4 != 0 {
                    self.reset = Some(ResetReason::SystemReset);
                }
            }
            0xE000_ED10 => self.scr = v & 0x16,
            0xE000_ED1C => self.shpr[0] = v & 0xC000_0000,
            0xE000_ED20 => self.shpr[1] = v & 0xC0C0_0000,
            _ => self.note(a, true, v),
        }
        self.next = 0;
    }

    fn timer_read(&mut self, a: u32) -> u32 {
        let t = &self.timers[(a >> 13 & 7) as usize];
        match a & 0x1FFF {
            0 => t.ctrl,
            4 => t.count(self.now),
            8 => t.pre,
            0x14 => t.mctrl,
            0x20 => t.mr0,
            0xA8 => t.ris,
            // PWM setup and matches: stored.
            0x24..=0x4C | 0x98..=0xA4 => self.reg(a),
            _ => {
                self.note(a, false, 0);
                self.reg(a)
            }
        }
    }

    /// Match registers and PWMCTRL take a key, 0x5A, in the top byte.
    fn timer_write(&mut self, a: u32, v: u32) {
        let i = (a >> 13 & 7) as usize;
        // PWM setup and matches, written by the thousand: only stored.
        if matches!(a & 0x1FFF, 0x24..=0x4C | 0x98..=0xA4) {
            return self.regs.insert(a, v);
        }
        let now = self.now;
        let t = &mut self.timers[i];
        t.settle(now);
        match a & 0x1FFF {
            0 => {
                if v & 2 != 0 {
                    t.tc = 0;
                }
                t.ctrl = v & 1;
            }
            4 => t.tc = v & 0xFFFF,
            8 => t.pre = v & 0xFFFF,
            0x14 => {
                t.mctrl = v & 7;
                // Matches 1 and up are not there.
                if v & 0x00FF_FFF8 != 0 {
                    self.note(a, true, v);
                }
            }
            0x20 => {
                t.mr0 = v & 0xFFFF;
                self.regs.insert(a, v);
            }
            0xAC => t.ris &= !v,
            _ => {
                self.regs.insert(a, v);
                self.note(a, true, v);
            }
        }
        self.timer_at[i] = self.timers[i].due();
        self.next = self.next.min(self.timer_at[i]);
    }

    fn io_read(&mut self, a: u32) -> u32 {
        match a {
            _ if (P0..P3 + 0x2000).contains(&a) => match a & 0x1FFF {
                0 => self.port_in(a),
                0x24 | 0x28 => 0,
                _ => self.generic_read(a),
            },
            _ if a >> 28 == 0xE => self.system_read(a),
            _ if (TIMERS..TIMERS + 0xC000).contains(&a) => self.timer_read(a),
            _ if a == WDT => self.wdt_cfg,
            _ if a == WDT + 8 => self.wdt_tc,
            // Not busy, room to send.
            0x4001_C00C | 0x4005_800C => 6,
            // The clocks are always ready.
            0x4006_0008 => u32::MAX,
            0x4006_000C => (self.reg(a) & 7) << 4,
            // STATUS: busy and error.
            _ if a == FMC + 4 => u32::from(self.fmc.op.is_some()) | u32::from(self.fmc.error) << 2,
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
            _ if a == USB + 4 => {
                self.usb_status | if self.usb_suspended { usb::SUSPEND } else { 0 }
            }
            _ if a == USB + 0x80 || a == USB + 0x8C => 0,
            _ if (USB + 0x18..USB + 0x34).contains(&a) => {
                self.usb_ep[((a - USB - 0x18) / 4) as usize]
            }
            _ => self.generic_read(a),
        }
    }

    /// A register with nothing behind it but storage.
    fn generic_read(&mut self, a: u32) -> u32 {
        // Each 8 KB block holds its first 256 bytes, up to 0x40080000.
        let held = a < 0x4008_0000 && a & 0x1FFF < 0x100;
        if !held || !stored(a) {
            self.note(a, false, 0);
        }
        if held {
            self.reg(a)
        } else {
            0
        }
    }

    fn generic_write(&mut self, a: u32, v: u32) {
        let held = a < 0x4008_0000 && a & 0x1FFF < 0x100;
        if !held || !stored(a) {
            self.note(a, true, v);
        }
        if held {
            self.regs.insert(a, v);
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
                _ => self.generic_write(a, v),
            };
            self.port_changed(port, old);
            return;
        }
        if a >> 28 == 0xE {
            return self.system_write(a, v);
        }
        if (TIMERS..TIMERS + 0xC000).contains(&a) {
            return self.timer_write(a, v);
        }
        match a {
            _ if a == WDT => {
                if v >> 16 == 0x5AFA {
                    let was = self.wdt_cfg & 1;
                    // WDTINT clears when written 0.
                    self.wdt_cfg = v & 3 | self.wdt_cfg & v & 4;
                    if v & 1 == 0 {
                        self.wdt_at = NEVER;
                    } else if was == 0 {
                        self.wdt_at = self.now + self.wdt_period();
                        self.next = 0;
                    }
                }
            }
            // Assumed to need no key: the manual check names none.
            _ if a == WDT + 8 => self.wdt_tc = v & 0xFF,
            _ if a == WDT + 0xC => {
                if v == 0x5AFA_55AA && self.wdt_cfg & 1 != 0 {
                    self.wdt_at = self.now + self.wdt_period();
                    self.next = 0;
                }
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
            // Signal control: 6 drives the wake-up signal (0x1078).
            _ if a == USB + 0x14 => {
                self.usb_wake |= v == 6;
                self.regs.insert(a, v);
            }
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
            _ => self.generic_write(a, v),
        }
    }

    /// The registers of the processor's own flash (see [`Fmc`]).
    fn internal_flash(&mut self, reg: u32, v: u32) {
        match reg {
            // ERR is cleared by writing 0, as the firmware does.
            4 => self.fmc.error &= v & 4 != 0,
            8 => {
                // START clears itself.
                self.regs.insert(FMC + 8, v & !0x40);
                if v & 0x40 != 0 {
                    let at = self.reg(FMC + 0x10) as usize;
                    self.fmc.start(v, at, &self.flash, self.now, &mut self.cut);
                    // The processor stops at once.
                    self.next = 0;
                }
            }
            0x0C => self.fmc.data(v),
            _ => {
                if reg == 0x10 {
                    self.fmc.address();
                }
                self.regs.insert(FMC + reg, v);
            }
        }
    }
}

impl Bus for Board {
    #[inline(always)]
    fn fetch(&self, a: u32) -> Option<u16> {
        let i = a as usize;
        let b = match self.flash.get(i..i + 2) {
            Some(b) => b,
            None if a >> 14 == 0x2000_0000 >> 14 => &self.ram[i & (RAM - 1)..],
            None => return None,
        };
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    fn io_from(&mut self, pc: u32) {
        self.pc = pc;
    }

    fn pending(&self) -> Option<(u32, i32)> {
        let mut ready = self.pending & self.enabled;
        let mut first = None;
        while ready != 0 {
            let n = ready.trailing_zeros();
            ready &= ready - 1;
            let p = self.priority_of(n);
            if first.is_none_or(|(_, q)| p < q) {
                first = Some((n, p));
            }
        }
        first
    }

    fn acknowledge(&mut self, num: u32) {
        self.pending &= !(1 << num);
    }

    fn priority(&self, num: u32) -> i32 {
        self.priority_of(num)
    }

    fn now_handling(&mut self, ipsr: u32) {
        self.ipsr = ipsr;
    }

    fn sleep_on_exit(&self) -> bool {
        self.scr & 2 != 0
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
