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
        s if s == slot(2, 9) => ("BT4", "Bluetooth 4"),
        s if s == slot(2, 10) => ("BT5", "Bluetooth 5"),
        s if s == slot(7, 6) => ("Effect", "RGB effect"),
        s if s == slot(7, 9) => ("Colour", "RGB colour"),
        s if s == slot(6, 5) => ("Bright +", "brightness up"),
        s if s == slot(6, 4) => ("Bright \u{2212}", "brightness down"),
        s if s == slot(6, 3) => ("Speed +", "effect speed up"),
        s if s == slot(6, 6) => ("Speed \u{2212}", "effect speed down"),
        _ => return None,
    };
    Some(FnDefault { cap, name })
}

/// Locked on the Fn layer (built-ins + X), as in the official configurator.
pub fn is_fn_locked(slot_: usize) -> bool {
    fn_default(slot_).is_some() || slot_ == slot(4, 11)
}
