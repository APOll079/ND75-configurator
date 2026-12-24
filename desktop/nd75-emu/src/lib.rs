//! Runs the ND75's own firmware (V1.03) on the PC: the processor, the screen,
//! the lights, the keys and the USB cable. Nothing here can reach a real
//! keyboard. The firmware is not part of this project; the user picks a file.

pub mod board;
pub mod cpu;
pub mod devices;
mod leds;
mod matrix;
mod pictures;
mod power;
pub mod radio;
mod storage;
mod transport;
pub mod usb;

pub use devices::{Time, LCD_H, LCD_W};
pub use pictures::DumpError;
pub use power::{Battery, CAPACITY_MAH};
pub use radio::{Conditions, DongleInterface, Status};
pub use storage::Memory;
pub use transport::{Emulator, Interface};

pub use board::{Access, ResetReason};
use board::{Board, FLASH, HZ};
use cpu::{Cpu, Fault};
use usb::Host;
pub use usb::{Failed, UsbFault, UsbInfo, UsbInterface};

/// A screen with its light off.
static BLACK: [u16; LCD_W * LCD_H] = [0; LCD_W * LCD_H];
/// Cycles between two looks at the USB bus (125 us).
const BUS: u64 = HZ / 8000;
/// The chip's boot ROM.
const BOOT_ROM: u32 = 0x1FFF_0000;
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
        .or_else(|| changed_firmware(file))
}

/// A bare V1.03 image that someone changed. Whether it works is what the
/// emulator is there to show.
fn changed_firmware(file: &[u8]) -> Option<Vec<u8>> {
    (file.len() == FLASH && file.starts_with(&START)).then(|| file.to_vec())
}

/// How the saved memory starts; pages that changed follow, each as
/// 0 (processor) or 1 (picture chip), its number and its bytes.
const SAVED: &[u8] = b"ND75EMU1";
const PAGE: usize = 1024;
/// Where the firmware stores its state (0xDEEE), after the 0xA5: these bytes
/// of its working memory in this order.
const STATE: usize = 0x8000;
const STATE_RAM: [usize; 16] = [
    0x146, 0x144, 0x15A, 0x155, 0x157, 0x188, 0x189, 0x18C, 0x18A, 0xDE, 0xDF, 0x4C, 0x1DB, 0x4F,
    0x1DA, 0x4D,
];
/// The link mode's place in it.
const LINK: usize = 10;
const RECORD: usize = 5 + PAGE;

/// A reset the chip did to itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restart {
    pub reason: ResetReason,
    /// Emulated time since power-on.
    pub millis: u64,
    /// The crash that led to it, if one did.
    pub fault: Option<Fault>,
}

pub struct Emu {
    /// The firmware as it came.
    image: Vec<u8>,
    cpu: Cpu,
    board: Board,
    pub host: Host,
    fault: Option<Fault>,
    hard_fault: Option<Fault>,
    restarts: u64,
    last_restart: Option<Restart>,
    /// The cycle the chip last started at.
    started: u64,
    /// Armed power cuts that have struck.
    cuts: u64,
    /// Matrix position of every key slot, 255 for none.
    slots: [u8; 256],
    /// The user's own read of the picture chip, if one is loaded.
    dump: Option<Vec<u8>>,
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
            board: Board::new(firmware.clone()),
            image: firmware,
            host: Host::default(),
            fault: None,
            hard_fault: None,
            restarts: 0,
            last_restart: None,
            started: 0,
            cuts: 0,
            slots,
            dump: None,
        };
        e.reset();
        e
    }

    fn reset(&mut self) {
        let f = &self.board.flash;
        let w = |a: usize| u32::from_le_bytes([f[a], f[a + 1], f[a + 2], f[a + 3]]);
        self.cpu.reset(w(0), w(4));
    }

    /// Cut the power and switch on again: what is in flash stays. An erase or
    /// write under way is left half done. The battery,
    /// the clock and the switches stay as they are.
    pub fn power_cycle(&mut self) {
        self.board.power_off();
        let mut b = Board::new(std::mem::take(&mut self.board.flash));
        b.chip = std::mem::take(&mut self.board.chip);
        b.i2c.time = self.board.i2c.time;
        b.radio = std::mem::take(&mut self.board.radio).restarted();
        b.i2c.power = std::mem::take(&mut self.board.i2c.power);
        b.i2c.power.off = false;
        b.matrix = std::mem::take(&mut self.board.matrix);
        b.matrix.restart();
        b.flash_writes = self.board.flash_writes;
        b.cut = self.board.cut;
        self.host.power_cycled();
        self.board = b;
        self.fault = None;
        self.hard_fault = None;
        self.restarts = 0;
        self.last_restart = None;
        self.started = 0;
        self.reset();
    }

    /// Cut the power in the middle of a later erase or write: once `bytes`
    /// more bytes of that memory have been erased or programmed. An erase
    /// counts its whole size. The keyboard starts again by itself.
    pub fn arm_power_cut(&mut self, memory: Memory, bytes: usize) {
        self.board.cut = Some((memory, bytes));
    }

    pub fn disarm_power_cut(&mut self) {
        self.board.cut = None;
    }

    /// How many armed power cuts have struck.
    pub fn power_cuts(&self) -> u64 {
        self.cuts
    }

    /// One of the memories is being erased or written.
    pub fn busy(&self) -> bool {
        self.board.fmc.op.is_some() || self.board.chip.op.is_some()
    }

    /// Everything the keyboard has stored: settings, keys, macros, pictures.
    /// Only what differs from a new keyboard, so none of the firmware. What
    /// is being erased or written at this moment is not in it yet.
    pub fn memory(&self) -> Vec<u8> {
        let mut out = SAVED.to_vec();
        let new_chip = self.new_chip().mem;
        let mut flash = self.board.flash.clone();
        // The real keyboard stores what it is doing when it goes to sleep, and
        // its battery bridges the rest. By now it has read the last state.
        if (self.board.now - self.started) / (HZ / 1000) > 3000
            && flash[STATE] == 0xA5
            && !self.powered_off()
        {
            for (i, a) in STATE_RAM.iter().enumerate() {
                flash[STATE + 1 + i] = self.board.ram8(*a);
            }
            // Comes back on the cable, or the app couldn't open it.
            flash[STATE + LINK] = 0;
        }
        let parts = [(&flash, &self.image), (&self.board.chip.mem, &new_chip)];
        for (part, (now, new)) in parts.into_iter().enumerate() {
            for (n, (a, b)) in now.chunks(PAGE).zip(new.chunks(PAGE)).enumerate() {
                if a != b {
                    out.push(part as u8);
                    out.extend((n as u32).to_le_bytes());
                    out.extend(a);
                }
            }
        }
        out
    }

    /// Changes when something is stored.
    pub fn writes(&self) -> u64 {
        self.board.flash_writes + self.board.chip.writes
    }

    /// Puts back what [`Self::memory`] gave and starts the keyboard again.
    /// False, and nothing changed, if it isn't that.
    pub fn restore(&mut self, saved: &[u8]) -> bool {
        let Some(pages) = saved.strip_prefix(SAVED) else {
            return false;
        };
        let mut flash = self.image.clone();
        let mut chip = self.new_chip();
        for r in pages.chunks(RECORD) {
            let [part @ 0..=1, a, b, c, d, bytes @ ..] = r else {
                return false;
            };
            let mem = if *part == 0 {
                &mut flash
            } else {
                &mut chip.mem
            };
            let at = u32::from_le_bytes([*a, *b, *c, *d]) as usize * PAGE;
            match mem.get_mut(at..at + PAGE) {
                Some(page) if bytes.len() == PAGE => page.copy_from_slice(bytes),
                _ => return false,
            }
        }
        // What was being written belongs to the old memory.
        self.board.fmc = Default::default();
        self.board.flash = flash;
        self.board.chip = chip;
        self.power_cycle();
        true
    }

    /// Back to a new keyboard.
    pub fn erase(&mut self) {
        self.restore(SAVED);
    }

    pub fn set_time(&mut self, t: Time) {
        self.board.i2c.time = t;
    }

    /// What the clock chip says.
    pub fn time(&self) -> Time {
        self.board.i2c.time
    }

    /// The battery's level, as the keyboard shows it, and whether the charger
    /// cable is in. The level stays there unless [`Self::set_battery_drain`]
    /// is on.
    pub fn set_battery(&mut self, percent: u8, charging: bool) {
        self.board.i2c.power.set_percent(percent);
        self.board.i2c.power.charging = charging;
    }

    /// Lets the level fall with what the keyboard draws, or rise while the
    /// cable is in. When it is empty without the cable the keyboard is off
    /// until the cable is back.
    pub fn set_battery_drain(&mut self, on: bool) {
        self.board.i2c.power.drain = on;
    }

    /// How many seconds the battery lives through in one of the keyboard's.
    pub fn set_battery_speed(&mut self, times: f64) {
        self.board.i2c.power.speed = times.max(0.0);
    }

    /// Level, voltage and current.
    pub fn battery(&self) -> Battery {
        self.board.i2c.power.battery()
    }

    /// What the gauge says the cell's temperature is.
    pub fn set_temperature(&mut self, celsius: f64) {
        self.board.i2c.power.celsius = celsius;
    }

    /// Fault: the battery gauge does not answer.
    pub fn set_gauge_missing(&mut self, missing: bool) {
        self.board.i2c.power.gauge_missing = missing;
    }

    /// The battery ran out.
    pub fn powered_off(&self) -> bool {
        self.board.i2c.power.off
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

    /// As [`Self::run_ms`], for finer timing.
    pub fn run_us(&mut self, us: u64) {
        self.run(us * HZ / 1_000_000);
    }

    fn run(&mut self, cycles: u64) {
        let mut end = self.board.now + cycles;
        if self.powered_off() && self.board.i2c.power.powered() {
            // The cable is back: it starts afresh, and time with it.
            self.power_cycle();
            end = cycles;
        }
        while self.board.now < end && self.fault.is_none() {
            if self.powered_off() {
                self.board.run_off(end);
                break;
            }
            if self.cpu.ipsr == 0 && !self.board.exception_waits() {
                self.host.poll(&mut self.board);
            }
            let stop = (self.board.now + BUS).min(end);
            if let Err(f) = self.run_to(stop) {
                self.fault = Some(f);
            }
            if self.board.dead {
                // An armed power cut: run the rest after the restart.
                end = end.saturating_sub(self.board.now);
                self.cuts += 1;
                self.power_cycle();
            }
        }
    }

    fn run_to(&mut self, stop: u64) -> Result<(), Fault> {
        while self.board.now < stop {
            let (cpu, b) = (&mut self.cpu, &mut self.board);
            if b.now >= b.next {
                b.events();
                if let Some(reason) = b.reset {
                    self.restart(reason);
                    continue;
                }
                if b.halted() {
                    // No instructions; look again before the next one.
                    b.now = b.next.clamp(b.now + 1, stop);
                    b.next = 0;
                    continue;
                }
            }
            if b.exception_waits() {
                match cpu.take_exception(b) {
                    Ok(cycles) => b.now += u64::from(cycles),
                    Err(f) => {
                        self.crash(f)?;
                        continue;
                    }
                }
                b.sleeping = cpu.waiting;
            }
            if cpu.waiting || cpu.locked {
                b.sleeping = cpu.waiting;
                b.now = b.next.clamp(b.now + 1, stop);
                continue;
            }
            match cpu.step(b) {
                Ok(cycles) => b.now += u64::from(cycles),
                Err(f) => self.crash(f)?,
            }
        }
        Ok(())
    }

    /// A fault: HardFault, or lockup if it can't be taken. An error stops the
    /// emulator, for what nothing would recover from.
    #[cold]
    fn crash(&mut self, mut f: Fault) -> Result<(), Fault> {
        if (BOOT_ROM..BOOT_ROM + 0x1000).contains(&f.pc) {
            f.what = "entered the boot ROM, which is not emulated".into();
            return Err(f);
        }
        match self.cpu.hard_fault(&mut self.board) {
            Ok(cycles) => {
                self.board.now += u64::from(cycles);
                self.hard_fault = Some(f);
                Ok(())
            }
            Err(_) => {
                self.cpu.locked = true;
                self.hard_fault = Some(f.clone());
                // Only the watchdog gets a real chip out of this.
                if self.board.watchdog_running() {
                    Ok(())
                } else {
                    f.what = format!("locked up: {}", f.what);
                    Err(f)
                }
            }
        }
    }

    fn restart(&mut self, reason: ResetReason) {
        self.restarts += 1;
        self.last_restart = Some(Restart {
            reason,
            millis: self.millis(),
            fault: self.hard_fault.take(),
        });
        self.board.reset_chip();
        self.started = self.board.now;
        self.reset();
    }

    /// How often the chip has reset itself since power-on.
    pub fn restarts(&self) -> u64 {
        self.restarts
    }

    /// The last time the chip reset itself, and why.
    pub fn last_restart(&self) -> Option<&Restart> {
        self.last_restart.as_ref()
    }

    /// A crash since the chip last started that the firmware's HardFault
    /// handler was given.
    pub fn hard_fault(&self) -> Option<&Fault> {
        self.hard_fault.as_ref()
    }

    /// Peripheral registers the firmware used that the emulator only stores:
    /// what they would do on the keyboard does not happen here.
    pub fn unmodeled(&self) -> Vec<Access> {
        self.board.unmodeled().copied().collect()
    }

    /// Press or release a key by its slot in the key map.
    pub fn key(&mut self, slot: usize, down: bool) {
        let Some(p) = self.position(slot) else {
            return;
        };
        self.board.matrix.key(p, down, self.board.now);
        self.wake();
    }

    pub fn release_all(&mut self) {
        self.board.matrix.release_all();
    }

    fn wake(&mut self) {
        if self.cpu.waiting {
            self.board.keys_changed();
        }
    }

    /// Makes every contact bounce for `ms` as it closes and opens; 0 for none.
    /// The same seed bounces the same way.
    pub fn set_bounce(&mut self, ms: f64, seed: u64) {
        let cycles = (ms.max(0.0) * HZ as f64 / 1000.0) as u64;
        self.board.matrix.set_bounce(cycles, seed);
    }

    /// Fault: a key that stays down.
    pub fn set_stuck(&mut self, slot: usize, stuck: bool) {
        if let Some(p) = self.position(slot) {
            self.board.matrix.stick(p, stuck, self.board.now);
            self.wake();
        }
    }

    /// Fault: a worn switch that loses contact while it is held.
    pub fn set_chatter(&mut self, slot: usize, chatters: bool) {
        if let Some(p) = self.position(slot) {
            self.board.matrix.chatter(p, chatters);
        }
    }

    fn position(&self, slot: usize) -> Option<u8> {
        self.slots.get(slot).copied().filter(|p| *p != 255)
    }

    /// The colour of a key's light, by its slot in the per-key page: how long
    /// its three PWM outputs are on, 255 being all of its turn.
    pub fn light(&self, slot: usize) -> [u8; 3] {
        let led = self
            .board
            .flash
            .get(0x15120 + slot)
            .map_or(255, |l| usize::from(*l));
        // 108 means no light; the tables hold 147.
        if led == 108 || led >= 147 {
            return [0; 3];
        }
        self.board.leds.colour(led, self.board.now)
    }

    /// Whether the screen's light is on.
    pub fn backlight(&self) -> bool {
        self.board.backlight()
    }

    /// The screen as RGB565, row by row; black while it is off.
    pub fn screen(&self) -> &[u16] {
        if self.board.backlight() && self.board.lcd.visible() {
            &self.board.lcd.fb
        } else {
            &BLACK
        }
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

    /// The whole of the picture flash chip as it is now, for saving to a file.
    /// With a dump loaded it holds vendor pictures: the user's own copy.
    pub fn flash_chip(&self) -> &[u8] {
        &self.board.chip.mem
    }

    /// Frames the firmware handed to the radio module.
    pub fn radio_frames(&self) -> &[Vec<u8>] {
        &self.board.radio.log
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_image_is_accepted_only_whole() {
        let mut f = vec![0xFF; FLASH];
        assert!(find_firmware(&f).is_none());
        f[..8].copy_from_slice(&START);
        assert_eq!(find_firmware(&f).as_ref(), Some(&f));
        assert!(find_firmware(&f[..FLASH - 1]).is_none());
        // Inside another file only the original is looked for.
        f.push(0);
        assert!(find_firmware(&f).is_none());
    }

    #[test]
    fn memory_is_saved_without_the_firmware() {
        let mut e = Emu::new(vec![0x5A; FLASH]);
        assert_eq!(e.memory(), SAVED);
        e.board.flash[0x9001] = 7;
        e.board.chip.mem[0x74_0100] = 9;
        let saved = e.memory();
        assert_eq!(saved.len(), SAVED.len() + 2 * RECORD);

        let mut other = Emu::new(vec![0x5A; FLASH]);
        assert!(other.restore(&saved));
        assert_eq!(other.board.flash[0x9001], 7);
        assert_eq!(other.board.chip.mem[0x74_0100], 9);
        // Damaged files change nothing.
        for bad in [&saved[..saved.len() - 1], b"", b"ND75EMU1\x02"] {
            assert!(!other.restore(bad));
        }
        assert!(!other.restore(&[SAVED, &[0xFF; RECORD]].concat()));
        assert_eq!(other.memory(), saved);
        other.erase();
        assert_eq!(other.memory(), SAVED);
    }
}
