//! Runs the ND75's own firmware (V1.03) on the PC: the processor, the screen,
//! the lights, the keys and the USB cable. Nothing here can reach a real
//! keyboard. The firmware is not part of this project; the user picks a file.

pub mod board;
pub mod cpu;
pub mod devices;
mod pictures;
mod transport;
pub mod usb;

pub use devices::{Time, LCD_H, LCD_W};
pub use transport::{Emulator, Interface};

use board::{Board, FLASH, HZ};
use cpu::{Cpu, Fault};
use usb::Host;

/// Cycles between two looks at the USB bus (125 us).
const BUS: u64 = HZ / 8000;
/// Sum of the image's 16-bit words.
const SUM: u16 = 0x25FD;
/// Stack and start address, the first bytes of the image.
const START: [u8; 8] = [0x98, 0x2D, 0, 0x20, 0x45, 0x3F, 1, 0];

/// Finds the V1.03 image in a file: the bare image, or the updater that
/// carries it as is.
pub fn find_firmware(file: &[u8]) -> Option<Vec<u8>> {
    file.windows(START.len())
        .enumerate()
        .filter(|(_, w)| *w == START)
        .filter_map(|(i, _)| file.get(i..i + FLASH))
        .find(|b| {
            let sum = b.as_chunks::<2>().0.iter().fold(0u16, |s, w| {
                s.wrapping_add(u16::from_le_bytes([w[0], w[1]]))
            });
            sum == SUM
        })
        .map(<[u8]>::to_vec)
}

pub struct Emu {
    cpu: Cpu,
    board: Board,
    pub host: Host,
    fault: Option<Fault>,
    /// Matrix position of every key slot, 255 for none.
    slots: [u8; 256],
}

impl Emu {
    pub fn new(firmware: Vec<u8>) -> Self {
        let mut slots = [255; 256];
        for p in 0..15 * 8 {
            if p % 8 < 6 {
                let slot = usize::from(firmware[0x1462C + p]);
                if slots[slot] == 255 {
                    slots[slot] = p as u8;
                }
            }
        }
        let mut e = Self {
            cpu: Cpu::default(),
            board: Board::new(firmware),
            host: Host::default(),
            fault: None,
            slots,
        };
        e.reset();
        e
    }

    fn reset(&mut self) {
        let f = &self.board.flash;
        let w = |a: usize| u32::from_le_bytes([f[a], f[a + 1], f[a + 2], f[a + 3]]);
        self.cpu.reset(w(0), w(4));
    }

    /// Off and on again: what is in flash stays.
    pub fn power_cycle(&mut self) {
        let mut b = Board::new(std::mem::take(&mut self.board.flash));
        b.chip = std::mem::take(&mut self.board.chip);
        b.i2c.time = self.board.i2c.time;
        b.i2c.battery = self.board.i2c.battery;
        b.charging = self.board.charging;
        self.board = b;
        self.host = Host::default();
        self.fault = None;
        self.reset();
    }

    pub fn set_time(&mut self, t: Time) {
        self.board.i2c.time = t;
    }

    /// What the clock chip says.
    pub fn time(&self) -> Time {
        self.board.i2c.time
    }

    pub fn set_battery(&mut self, percent: u8, charging: bool) {
        self.board.i2c.battery = percent.min(100);
        self.board.charging = charging;
    }

    /// Why it stopped, if it did.
    pub fn stopped(&self) -> Option<&Fault> {
        self.fault.as_ref()
    }

    pub fn asleep(&self) -> bool {
        self.cpu.waiting
    }

    /// Emulated time since power-on, in milliseconds.
    pub fn millis(&self) -> u64 {
        self.board.now / (HZ / 1000)
    }

    pub fn run_ms(&mut self, ms: u64) {
        self.run(ms * HZ / 1000);
    }

    fn run(&mut self, cycles: u64) {
        let end = self.board.now + cycles;
        while self.board.now < end && self.fault.is_none() {
            if self.cpu.ipsr == 0 && !self.board.exception_waits() {
                self.host.poll(&mut self.board);
            }
            let stop = (self.board.now + BUS).min(end);
            if let Err(f) = self.run_to(stop) {
                self.fault = Some(f);
            }
        }
    }

    fn run_to(&mut self, stop: u64) -> Result<(), Fault> {
        let (cpu, b) = (&mut self.cpu, &mut self.board);
        while b.now < stop {
            if b.now >= b.next {
                b.events();
            }
            if cpu.ipsr == 0 && b.exception_waits() {
                cpu.waiting = false;
                if !cpu.primask {
                    if let Some(n) = b.take_exception() {
                        b.now += u64::from(cpu.exception(b, n)?);
                    }
                }
            }
            if cpu.waiting {
                b.now = b.next.clamp(b.now + 1, stop);
                continue;
            }
            b.now += u64::from(cpu.step(b)?);
        }
        Ok(())
    }

    /// Press or release a key by its slot in the key map.
    pub fn key(&mut self, slot: usize, down: bool) {
        let p = self.slots.get(slot).copied().unwrap_or(255);
        if p == 255 {
            return;
        }
        self.board.pressed.retain(|q| *q != p);
        if down {
            self.board.pressed.push(p);
        }
        if self.cpu.waiting {
            self.board.keys_changed();
        }
    }

    pub fn release_all(&mut self) {
        self.board.pressed.clear();
    }

    /// The colour of a key's light, by its slot in the per-key page.
    pub fn light(&self, slot: usize) -> [u8; 3] {
        let led = self
            .board
            .flash
            .get(0x15120 + slot)
            .map_or(255, |l| usize::from(*l));
        // 108 means no light; the tables hold 147.
        if led == 108 || led >= 147 || self.asleep() {
            return [0; 3];
        }
        [0x179C, 0x18C2, 0x19E8].map(|a| self.board.ram16(a + 2 * led).min(255) as u8)
    }

    /// The screen as RGB565, row by row.
    pub fn screen(&self) -> &[u16] {
        &self.board.lcd.fb
    }

    /// Changes whenever the screen does.
    pub fn screen_generation(&self) -> u64 {
        self.board.lcd.generation
    }

    /// A byte of the firmware's working memory.
    pub fn peek(&self, at: usize) -> u8 {
        self.board.ram8(at)
    }

    /// 0 USB, 1 Bluetooth, 2 the dongle.
    pub fn link_mode(&self) -> u8 {
        self.board.ram8(0xDE)
    }

    /// The whole of the picture flash chip.
    pub fn flash_chip(&self) -> &[u8] {
        &self.board.chip.mem
    }

    /// Frames the firmware handed to the radio module.
    pub fn radio_frames(&self) -> &[Vec<u8>] {
        &self.board.radio
    }
}
