//! The battery, its fuel gauge (I2C 0xC6) and the charger.
//!
//! The gauge is a CellWise CW2217 type (FIRMWARE_DECODE_5 section 2): chip id
//! 0xA0 in register 0, cell voltage in 2/3 (312.5 uV a count), state of
//! charge in 4/5 (percent, 1/256), temperature in 6 (degrees = value/2 - 40),
//! mode in 8, profile in 0x10..0x5F. The firmware shows 96 % of the gauge as
//! 100 %. The capacity, the loads and the cell's curve are assumed: the
//! project has no schematic and no battery data.

/// Assumed cell capacity.
pub const CAPACITY_MAH: f64 = 4000.0;
/// Processor at 48 MHz and in deep sleep (SN32F290 manual p.263).
const MCU_AWAKE_MA: f64 = 12.0;
const MCU_SLEEP_MA: f64 = 0.002;
/// Assumed: the rest of the board, always.
const BOARD_MA: f64 = 0.1;
/// Assumed: current of one LED colour while its row is on. A row is on for one
/// of 21 slices, so full duty averages a 21st of this.
pub const LED_PEAK_MA: f64 = 20.0;
/// Assumed: screen backlight, and the radio module while linked or searching.
const BACKLIGHT_MA: f64 = 20.0;
const BLUETOOTH_MA: f64 = 3.0;
const DONGLE_MA: f64 = 5.0;
/// Assumed charger: constant current up to 80 %, then tapering, done at 100 %.
const CHARGE_MA: f64 = 500.0;
const CHARGE_END_MA: f64 = 50.0;
/// Assumed internal resistance.
const CELL_OHM: f64 = 0.15;
/// Assumed resting voltage of a generic Li-ion cell: (percent, volts).
const CURVE: [(f64, f64); 12] = [
    (0.0, 3.00),
    (5.0, 3.50),
    (10.0, 3.60),
    (20.0, 3.70),
    (30.0, 3.75),
    (40.0, 3.79),
    (50.0, 3.83),
    (60.0, 3.88),
    (70.0, 3.95),
    (80.0, 4.02),
    (90.0, 4.10),
    (100.0, 4.20),
];

/// What draws current right now.
pub(crate) struct Load {
    pub asleep: bool,
    /// Sum of the LED duties, each 0 to 256.
    pub led_duty: u32,
    pub backlight: bool,
    /// 0 USB, 1 Bluetooth, 2 the dongle.
    pub link: u8,
}

/// The battery as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    /// What the keyboard would show.
    pub percent: u8,
    /// At the cell's terminals.
    pub volts: f64,
    /// Into the battery; negative while it drains.
    pub milliamps: f64,
    /// The cable is in.
    pub charging: bool,
    /// The charger is done.
    pub full: bool,
}

pub struct Power {
    /// The gauge's own percent, 0 to 100.
    soc: f64,
    /// The cable gives power, if it is in.
    pub charging: bool,
    /// The cable is out.
    pub unplugged: bool,
    /// The level moves with time.
    pub drain: bool,
    /// How many seconds of battery pass in one.
    pub speed: f64,
    pub celsius: f64,
    /// Fault: the gauge does not answer.
    pub gauge_missing: bool,
    /// The battery ran out and nothing else powers the keyboard.
    pub off: bool,
    /// Registers the firmware wrote; the gauge keeps them while it has power.
    regs: [u8; 256],
    milliamps: f64,
}

impl Default for Power {
    fn default() -> Self {
        let mut p = Self {
            soc: 0.0,
            charging: false,
            unplugged: false,
            drain: false,
            speed: 1.0,
            celsius: 25.0,
            gauge_missing: false,
            off: false,
            regs: [0; 256],
            milliamps: 0.0,
        };
        p.set_percent(80);
        p
    }
}

impl Power {
    /// The level as the keyboard shows it.
    pub fn set_percent(&mut self, percent: u8) {
        self.soc = match percent {
            100.. => 100.0,
            // A little over, so that rounding down gives the number back.
            p => f64::from(p) * 0.96 + 0.125,
        };
    }

    fn percent(&self) -> u8 {
        (self.soc / 0.96).min(100.0) as u8
    }

    /// Power comes in over the cable.
    pub(crate) fn powered(&self) -> bool {
        self.charging && !self.unplugged
    }

    fn full(&self) -> bool {
        self.powered() && self.soc >= 100.0
    }

    fn volts(&self) -> f64 {
        let i = CURVE
            .iter()
            .position(|p| p.0 >= self.soc)
            .unwrap_or(CURVE.len() - 1)
            .max(1);
        let ((x0, y0), (x1, y1)) = (CURVE[i - 1], CURVE[i]);
        let rest = y0 + (y1 - y0) * (self.soc - x0) / (x1 - x0);
        (rest + self.milliamps / 1000.0 * CELL_OHM).min(4.2)
    }

    pub fn battery(&self) -> Battery {
        Battery {
            percent: self.percent(),
            volts: self.volts(),
            milliamps: self.milliamps,
            charging: self.powered(),
            full: self.full(),
        }
    }

    /// `seconds` of emulated time went by with this load.
    pub(crate) fn step(&mut self, seconds: f64, load: Load) {
        self.milliamps = if self.powered() {
            // The cable runs the keyboard; this is what goes into the cell.
            if self.soc >= 100.0 {
                0.0
            } else {
                (CHARGE_MA * (100.0 - self.soc) / 20.0).clamp(CHARGE_END_MA, CHARGE_MA)
            }
        } else {
            let mut ma = BOARD_MA + f64::from(load.led_duty) / 256.0 * LED_PEAK_MA / 21.0;
            if load.asleep {
                ma += MCU_SLEEP_MA;
            } else {
                ma += MCU_AWAKE_MA;
                ma += match load.link {
                    1 => BLUETOOTH_MA,
                    2 => DONGLE_MA,
                    _ => 0.0,
                };
            }
            if load.backlight {
                ma += BACKLIGHT_MA;
            }
            -ma
        };
        if !self.drain {
            return;
        }
        let change = self.milliamps * seconds * self.speed / 3600.0 / CAPACITY_MAH * 100.0;
        self.soc = (self.soc + change).clamp(0.0, 100.0);
        if self.soc <= 0.0 && !self.powered() {
            self.off = true;
        }
    }

    /// Whether the charger pins P1.17 (cable) and P1.16 (done) are high
    /// (FIRMWARE_DECODE_5 section 2.6).
    pub(crate) fn pins(&self) -> (bool, bool) {
        (self.powered(), self.full())
    }

    pub(crate) fn read(&self, reg: u8) -> u8 {
        let vcell = (self.volts() * 3200.0) as u16;
        let soc = (self.soc * 256.0) as u16;
        match reg {
            0 => 0xA0,
            2 => (vcell >> 8) as u8,
            3 => vcell as u8,
            4 => (soc >> 8) as u8,
            5 => soc as u8,
            6 => ((self.celsius + 40.0) * 2.0).clamp(0.0, 255.0) as u8,
            r => self.regs[usize::from(r)],
        }
    }

    pub(crate) fn write(&mut self, reg: u8, v: u8) {
        self.regs[usize::from(reg)] = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(led_duty: u32) -> Load {
        Load {
            asleep: false,
            led_duty,
            backlight: false,
            link: 0,
        }
    }

    #[test]
    fn levels_come_back_as_set() {
        let mut p = Power::default();
        for n in 0..=100 {
            p.set_percent(n);
            assert_eq!(p.percent(), n);
            let soc = u32::from(p.read(4)) << 8 | u32::from(p.read(5));
            // As the firmware works it out.
            assert_eq!((soc * 100 / 24576).min(100), u32::from(n));
        }
    }

    #[test]
    fn it_drains_only_when_asked_and_charges_to_full() {
        let mut p = Power::default();
        p.step(3600.0, load(0));
        assert_eq!(p.percent(), 80);
        p.drain = true;
        p.step(3600.0, load(0));
        let idle = p.soc;
        p.set_percent(80);
        p.step(3600.0, load(83 * 3 * 253));
        assert!(p.soc < idle && idle < 77.0, "{idle} {}", p.soc);
        p.charging = true;
        let low = p.volts();
        for _ in 0..24 * 60 {
            p.step(60.0, load(0));
        }
        assert!(p.full() && p.volts() > low);
        assert_eq!(p.percent(), 100);
    }
}
