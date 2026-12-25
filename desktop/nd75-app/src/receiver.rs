//! Read-only check for the keyboard and the 2.4G dongle. Looks at the USB device list in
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
    /// Bus and device number: a new one every time the keyboard appears.
    pub keyboard_at: Option<u64>,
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

pub const DONGLE_NOTE: &str = "2.4G dongle found. Choose it above.";

fn hex(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim(), 16).ok()
}

#[cfg(target_os = "linux")]
pub fn scan() -> Seen {
    scan_in(std::path::Path::new("/sys/bus/usb/devices"))
}

#[cfg(any(target_os = "linux", test))]
fn scan_in(dir: &std::path::Path) -> Seen {
    let number = |p: &std::path::Path, f: &str| {
        let text = std::fs::read_to_string(p.join(f)).ok()?;
        text.trim().parse::<u64>().ok()
    };
    let mut at = None;
    let ids: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let v = hex(&std::fs::read_to_string(p.join("idVendor")).ok()?)?;
            let d = hex(&std::fs::read_to_string(p.join("idProduct")).ok()?)?;
            if (v, d) == KEYBOARD {
                let bus = number(&p, "busnum").unwrap_or(0);
                at = Some(bus << 32 | number(&p, "devnum").unwrap_or(0));
            }
            Some((v, d))
        })
        .collect();
    Seen {
        keyboard_at: at,
        ..Seen::from_ids(ids)
    }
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
    fn a_replugged_keyboard_has_a_new_number() {
        let d = std::env::temp_dir().join(format!("nd75-sys-{}", std::process::id()));
        let k = d.join("1-2");
        std::fs::create_dir_all(&k).unwrap();
        let put = |f: &str, t: &str| std::fs::write(k.join(f), t).unwrap();
        assert_eq!(scan_in(&d).keyboard_at, None);
        put("idVendor", "36b5\n");
        put("idProduct", "2ba7\n");
        put("busnum", "1\n");
        put("devnum", "5\n");
        let first = scan_in(&d);
        assert!(first.keyboard && first.keyboard_at.is_some());
        put("devnum", "6\n");
        assert_ne!(scan_in(&d).keyboard_at, first.keyboard_at);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn parses_sysfs_hex() {
        assert_eq!(hex("05ac\n"), Some(0x05ac));
        assert_eq!(hex("zz"), None);
    }
}
