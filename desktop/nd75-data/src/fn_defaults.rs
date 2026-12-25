//! Port of `fn-defaults.ts`.
pub struct FnDefault {
    pub cap: &'static str,
    pub name: &'static str,
}

const fn slot(page: usize, page_number: usize) -> usize {
    page * 16 + page_number
}

/// `cap` fits on a 1u key; `name` is for text.
pub fn fn_default(slot_: usize) -> Option<FnDefault> {
    let (cap, name) = match slot_ {
        s if s == slot(0, 1) => ("Reset", "Reset"),
        s if s == slot(2, 6) => ("BT1", "Bluetooth 1"),
        s if s == slot(2, 7) => ("BT2", "Bluetooth 2"),
        s if s == slot(2, 8) => ("BT3", "Bluetooth 3"),
        s if s == slot(2, 9) => ("2.4G", "2.4 GHz"),
        s if s == slot(2, 10) => ("USB", "USB mode"),
        s if s == slot(7, 6) => ("Effect", "RGB effect"),
        s if s == slot(7, 9) => ("Colour", "RGB colour"),
        s if s == slot(6, 5) => ("Bright +", "brightness up"),
        s if s == slot(6, 4) => ("Bright \u{2212}", "brightness down"),
        s if s == slot(6, 3) => ("Speed +", "effect speed up"),
        s if s == slot(6, 6) => ("Speed \u{2212}", "effect speed down"),
        // The firmware acts on these itself and never reads the entry either.
        s if s == slot(0, 6) => ("Bright \u{2212}", "brightness down"),
        s if s == slot(0, 7) => ("Bright +", "brightness up"),
        s if s == slot(7, 7) => ("Screen", "screen on or off"),
        s if s == slot(1, 14) => ("Menu \u{2212}", "screen menu previous"),
        s if s == slot(1, 15) => ("Menu +", "screen menu next"),
        s if s == slot(5, 5) => ("Menu OK", "screen menu select"),
        s if s == slot(5, 12) => ("Win lock", "Windows key lock"),
        s if s == slot(4, 1) || s == slot(5, 1) || s == slot(5, 2) => {
            ("None", "nothing on this board")
        }
        // ANSI backslash, ISO #: held, the factory colour test.
        s if s == slot(4, 3) || s == slot(6, 11) => ("Test", "colour test"),
        _ => return None,
    };
    Some(FnDefault { cap, name })
}

/// Locked on the Fn layer: the built-ins and X.
pub fn is_fn_locked(slot_: usize) -> bool {
    fn_default(slot_).is_some() || slot_ == slot(4, 11)
}

/// What an empty Fn-layer key sends when that isn't the same as without Fn.
/// The key can be changed; [`fn_default`]'s can't.
pub struct FnMedia {
    pub cap: &'static str,
    pub name: &'static str,
    /// A consumer usage, or with `modifiers` set a keyboard one.
    pub usage: u16,
    pub modifiers: u8,
}

impl FnMedia {
    /// The keymap entry that does the same.
    pub fn bytes(&self) -> [u8; 4] {
        let [lo, hi] = self.usage.to_le_bytes();
        if self.modifiers == 0 {
            [0x03, lo, hi, 0]
        } else {
            [0x02, self.modifiers, lo, 0]
        }
    }

    /// The reports a tap gives: (USB endpoint, bytes).
    pub fn sends(&self) -> Vec<(usize, Vec<u8>)> {
        let [lo, hi] = self.usage.to_le_bytes();
        if self.modifiers == 0 {
            vec![(2, vec![3, lo, hi]), (2, vec![3, 0, 0])]
        } else {
            vec![
                (1, vec![self.modifiers, 0, lo, 0, 0, 0, 0, 0]),
                (1, vec![0; 8]),
            ]
        }
    }
}

/// What Fn + this key does while its Fn-layer entry is empty. None: nothing of
/// its own, or a built-in ([`fn_default`]).
pub fn fn_media(slot_: usize) -> Option<FnMedia> {
    let (cap, name, usage, modifiers) = match slot_.checked_sub(slot(0, 0))? {
        2 => ("Player", "media player", 0x183, 0),
        3 => ("Calc", "calculator", 0x192, 0),
        4 => ("Win+Tab", "Win+Tab", 0x2b, 0x08),
        5 => ("Win+E", "Win+E", 0x08, 0x08),
        8 => ("Prev", "previous track", 0xb6, 0),
        9 => ("Play", "play/pause", 0xcd, 0),
        10 => ("Next", "next track", 0xb5, 0),
        11 => ("Mute", "mute", 0xe2, 0),
        12 => ("Vol \u{2212}", "volume down", 0xea, 0),
        13 => ("Vol +", "volume up", 0xe9, 0),
        _ => return None,
    };
    Some(FnMedia {
        cap,
        name,
        usage,
        modifiers,
    })
}
