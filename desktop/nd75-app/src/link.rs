//! Keeping up with a real keyboard: when to open it again, and over what. The
//! worker asks every couple of seconds with what is on the bus; nothing here
//! touches a device.

/// What is plugged in. The keyboard's number changes every time it comes back
/// onto the bus, so a quick replug (or a PC that slept) isn't missed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bus {
    pub keyboard: Option<u64>,
    pub dongle: bool,
}

#[cfg(target_os = "linux")]
pub fn bus() -> Bus {
    let s = crate::receiver::scan();
    Bus {
        keyboard: s.keyboard_at,
        dongle: s.dongle,
    }
}

#[cfg(not(target_os = "linux"))]
pub fn bus() -> Bus {
    Bus {
        keyboard: nd75_protocol::hid::is_present().then_some(0),
        dongle: nd75_protocol::dongle::is_present(),
    }
}

/// How the app is connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum On {
    #[default]
    Nothing,
    Usb,
    Radio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// It is gone: drop it and say so.
    Lost,
    /// Open it over the cable.
    Usb,
    /// Ask the keyboard through the dongle.
    Radio,
}

/// Every this many looks the dongle is asked: the question can take a while.
const RADIO_EVERY: u32 = 3;

#[derive(Default)]
pub struct Watch {
    /// The user wants a real keyboard.
    active: bool,
    on: On,
    /// The keyboard's number when it was opened over the cable, or when
    /// opening it failed with the dongle still doing the work.
    seen: Option<u64>,
    misses: u8,
    looks: u32,
}

impl Watch {
    pub fn active(&self) -> bool {
        self.active
    }

    /// Disconnected by the user, or another kind of keyboard is in use.
    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// The state after an attempt to connect.
    pub fn now_on(&mut self, on: On, bus: Bus) {
        self.active = true;
        self.on = on;
        self.seen = bus.keyboard;
        self.misses = 0;
    }

    pub fn look(&mut self, bus: Bus) -> Option<Do> {
        if !self.active {
            return None;
        }
        self.looks = self.looks.wrapping_add(1);
        match self.on {
            On::Usb => match bus.keyboard {
                Some(k) if Some(k) == self.seen => {
                    self.misses = 0;
                    None
                }
                // It left and came back between two looks: the open handle
                // is dead.
                Some(_) => {
                    self.on = On::Nothing;
                    Some(Do::Lost)
                }
                None => self.missed(),
            },
            // The cable is better than the dongle. One try each time the
            // keyboard comes onto the bus.
            On::Radio => {
                let new = bus.keyboard.is_some() && bus.keyboard != self.seen;
                self.seen = bus.keyboard;
                if new {
                    Some(Do::Usb)
                } else if bus.dongle {
                    self.misses = 0;
                    None
                } else {
                    self.missed()
                }
            }
            On::Nothing => {
                let radio = bus.dongle && self.looks.is_multiple_of(RADIO_EVERY);
                if radio {
                    Some(Do::Radio)
                } else {
                    bus.keyboard.map(|_| Do::Usb)
                }
            }
        }
    }

    /// Two looks in a row without it.
    fn missed(&mut self) -> Option<Do> {
        self.misses += 1;
        (self.misses >= 2).then(|| {
            self.on = On::Nothing;
            self.misses = 0;
            Do::Lost
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Bus = Bus {
        keyboard: None,
        dongle: false,
    };

    fn cable(n: u64) -> Bus {
        Bus {
            keyboard: Some(n),
            dongle: false,
        }
    }

    const DONGLE: Bus = Bus {
        keyboard: None,
        dongle: true,
    };

    #[test]
    fn a_keyboard_that_isnt_there_at_start_is_taken_when_it_arrives() {
        let mut w = Watch::default();
        assert_eq!(w.look(cable(1)), None);
        w.now_on(On::Nothing, NONE);
        assert_eq!(w.look(NONE), None);
        assert_eq!(w.look(cable(4)), Some(Do::Usb));
        w.now_on(On::Usb, cable(4));
        assert_eq!(w.look(cable(4)), None);
    }

    #[test]
    fn unplugging_takes_two_looks_and_a_quick_replug_reopens() {
        let mut w = Watch::default();
        w.now_on(On::Usb, cable(4));
        assert_eq!(w.look(NONE), None);
        assert_eq!(w.look(cable(4)), None);
        assert_eq!(w.look(NONE), None);
        assert_eq!(w.look(NONE), Some(Do::Lost));
        assert_eq!(w.look(cable(5)), Some(Do::Usb));
        w.now_on(On::Usb, cable(5));
        // Gone and back between two looks, or the PC slept.
        assert_eq!(w.look(cable(6)), Some(Do::Lost));
        assert_eq!(w.look(cable(6)), Some(Do::Usb));
    }

    #[test]
    fn a_pulled_dongle_is_noticed_and_comes_back() {
        let mut w = Watch::default();
        w.now_on(On::Radio, DONGLE);
        assert_eq!(w.look(DONGLE), None);
        assert_eq!(w.look(NONE), None);
        assert_eq!(w.look(NONE), Some(Do::Lost));
        let asked: Vec<_> = (0..6).filter_map(|_| w.look(DONGLE)).collect();
        assert_eq!(asked, [Do::Radio, Do::Radio]);
    }

    #[test]
    fn the_cable_takes_over_from_the_dongle_once_per_plug() {
        let mut w = Watch::default();
        w.now_on(On::Radio, DONGLE);
        let both = |n| Bus {
            keyboard: Some(n),
            dongle: true,
        };
        assert_eq!(w.look(both(7)), Some(Do::Usb));
        // It didn't open: the dongle stays, without asking again and again.
        assert_eq!(w.look(both(7)), None);
        assert_eq!(w.look(DONGLE), None);
        assert_eq!(w.look(both(8)), Some(Do::Usb));
    }

    #[test]
    fn after_disconnect_nothing_is_opened() {
        let mut w = Watch::default();
        w.now_on(On::Usb, cable(1));
        w.stop();
        assert!(!w.active());
        assert_eq!(w.look(cable(2)), None);
        assert_eq!(w.look(DONGLE), None);
    }
}
