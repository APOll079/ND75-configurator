//! Read-only check for the 2.4G dongle. Looks at the USB device list in
//! sysfs only; never opens or writes to the dongle.

pub const KEYBOARD: (u16, u16) = (0x36b5, 0x2ba7);
pub const DONGLE: (u16, u16) = (0x05ac, 0x024f);
/// The Microdia revision.
pub const DONGLE_ALT: (u16, u16) = (0x0c45, 0xfefe);

/// What is plugged in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub keyboard: bool,
    pub dongle: bool,
}

impl Seen {
    /// The dongle is there and the keyboard isn't.
    pub fn dongle_only(self) -> bool {
        self.dongle && !self.keyboard
    }

    pub fn from_ids(ids: impl IntoIterator<Item = (u16, u16)>) -> Self {
        let mut s = Self::default();
        for id in ids {
            s.keyboard |= id == KEYBOARD;
            s.dongle |= id == DONGLE || id == DONGLE_ALT;
        }
        s
    }
}

pub const DONGLE_NOTE: &str = "Found the 2.4G dongle. Pick 2.4G dongle above to use its lighting.";

fn hex(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim(), 16).ok()
}

#[cfg(target_os = "linux")]
pub fn scan() -> Seen {
    let ids = std::fs::read_dir("/sys/bus/usb/devices")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let v = hex(&std::fs::read_to_string(p.join("idVendor")).ok()?)?;
            let d = hex(&std::fs::read_to_string(p.join("idProduct")).ok()?)?;
            Some((v, d))
        });
    Seen::from_ids(ids)
}

#[cfg(not(target_os = "linux"))]
pub fn scan() -> Seen {
    Seen::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dongle_without_keyboard() {
        let s = Seen::from_ids([(0x1d6b, 0x0002), DONGLE]);
        assert!(s.dongle_only());
        assert!(!Seen::from_ids([DONGLE, KEYBOARD]).dongle_only());
        assert!(!Seen::from_ids([]).dongle_only());
    }

    #[test]
    fn parses_sysfs_hex() {
        assert_eq!(hex("05ac\n"), Some(0x05ac));
        assert_eq!(hex("zz"), None);
    }
}
