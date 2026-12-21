//! Key tester: which board key a pressed OS key corresponds to.
use eframe::egui::Key;
use nd75_data::layout::LayoutDef;
use nd75_protocol::{KeyBinding, KeyPage};
use std::collections::HashSet;

/// HID usage of the key at this physical position (the OS reports where a
/// key is, not what it types).
pub fn usage_of(k: Key) -> Option<u8> {
    use Key::*;
    Some(match k {
        A => 0x04,
        B => 0x05,
        C => 0x06,
        D => 0x07,
        E => 0x08,
        F => 0x09,
        G => 0x0a,
        H => 0x0b,
        I => 0x0c,
        J => 0x0d,
        K => 0x0e,
        L => 0x0f,
        M => 0x10,
        N => 0x11,
        O => 0x12,
        P => 0x13,
        Q => 0x14,
        R => 0x15,
        S => 0x16,
        T => 0x17,
        U => 0x18,
        V => 0x19,
        W => 0x1a,
        X => 0x1b,
        Y => 0x1c,
        Z => 0x1d,
        Num1 => 0x1e,
        Num2 => 0x1f,
        Num3 => 0x20,
        Num4 => 0x21,
        Num5 => 0x22,
        Num6 => 0x23,
        Num7 => 0x24,
        Num8 => 0x25,
        Num9 => 0x26,
        Num0 => 0x27,
        Enter => 0x28,
        Escape => 0x29,
        Backspace => 0x2a,
        Tab => 0x2b,
        Space => 0x2c,
        Minus => 0x2d,
        Equals => 0x2e,
        OpenBracket => 0x2f,
        CloseBracket => 0x30,
        Backslash => 0x31,
        Semicolon => 0x33,
        Quote => 0x34,
        Backtick => 0x35,
        Comma => 0x36,
        Period => 0x37,
        Slash => 0x38,
        F1 => 0x3a,
        F2 => 0x3b,
        F3 => 0x3c,
        F4 => 0x3d,
        F5 => 0x3e,
        F6 => 0x3f,
        F7 => 0x40,
        F8 => 0x41,
        F9 => 0x42,
        F10 => 0x43,
        F11 => 0x44,
        F12 => 0x45,
        Insert => 0x49,
        Home => 0x4a,
        PageUp => 0x4b,
        Delete => 0x4c,
        End => 0x4d,
        PageDown => 0x4e,
        ArrowRight => 0x4f,
        ArrowLeft => 0x50,
        ArrowDown => 0x51,
        ArrowUp => 0x52,
        _ => return None,
    })
}

/// The keyboard usages a binding sends (modifier keys are kept either as
/// usage 0xE0-0xE7 or as a modifier mask with no key).
fn usages(b: &KeyBinding) -> Vec<u8> {
    if b.page != KeyPage::Keyboard {
        return Vec::new();
    }
    if b.usage_low == 0 && b.modifiers.count_ones() == 1 {
        return vec![0xe0 + b.modifiers.trailing_zeros() as u8];
    }
    vec![b.usage_low]
}

/// Board slots whose current binding sends `usage`.
pub fn slots_for(layout: &LayoutDef, map: Option<&[KeyBinding]>, usage: u8) -> HashSet<usize> {
    layout
        .keys
        .iter()
        .filter(|k| {
            let b = map
                .and_then(|m| m.get(k.slot))
                .filter(|b| !nd75_data::labels::is_unbound(b))
                .unwrap_or(&k.default_base);
            usages(b).contains(&usage)
        })
        .map(|k| k.slot)
        .collect()
}

/// Board slots whose binding on the Fn layer sends `usage`. Unlike
/// `slots_for` there is no default to fall back on, so a layer that has not
/// been read matches nothing.
pub fn slots_for_fn(layout: &LayoutDef, fn_map: &[KeyBinding], usage: u8) -> HashSet<usize> {
    layout
        .keys
        .iter()
        .filter(|k| {
            fn_map
                .get(k.slot)
                .filter(|b| !nd75_data::labels::is_unbound(b))
                .is_some_and(|b| usages(b).contains(&usage))
        })
        .map(|k| k.slot)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_data::layout::{layout, Variant};

    #[test]
    fn a_pressed_key_finds_its_board_key() {
        let l = layout(Variant::Iso);
        let a = slots_for(&l, None, usage_of(Key::A).unwrap());
        assert_eq!(a.len(), 1);
        let shifts = slots_for(&l, None, 0xe1);
        assert_eq!(shifts.len(), 1);
    }

    #[test]
    fn a_remapped_key_answers_for_its_new_usage() {
        let l = layout(Variant::Iso);
        let q = l
            .keys
            .iter()
            .find(|k| k.default_base == KeyBinding::key(0x14))
            .unwrap()
            .slot;
        let mut map = vec![KeyBinding::default(); 144];
        map[q] = KeyBinding::key(0x04);
        assert!(slots_for(&l, Some(&map), 0x04).contains(&q));
        assert!(!slots_for(&l, Some(&map), 0x14).contains(&q));
    }
}
