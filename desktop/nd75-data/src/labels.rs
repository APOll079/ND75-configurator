//! Port of `binding-label.ts`.
use crate::legends::{by_usage, LegendSet};
use crate::{KeyBinding, KeyPage};

fn key_name(u: u8) -> Option<String> {
    let s: &str = match u {
        0x1e => "1",
        0x1f => "2",
        0x20 => "3",
        0x21 => "4",
        0x22 => "5",
        0x23 => "6",
        0x24 => "7",
        0x25 => "8",
        0x26 => "9",
        0x27 => "0",
        0x28 => "ENTER",
        0x29 => "ESC",
        0x2a => "BKSP",
        0x2b => "TAB",
        0x2c => "SPACE",
        0x2d => "-",
        0x2e => "=",
        0x2f => "[",
        0x30 => "]",
        0x31 => "\\",
        0x32 => "#",
        0x33 => ";",
        0x34 => "'",
        0x35 => "`",
        0x36 => ",",
        0x37 => ".",
        0x38 => "/",
        0x39 => "CAPS",
        0x46 => "PRTSC",
        0x47 => "SCRLK",
        0x48 => "PAUSE",
        0x49 => "INS",
        0x4a => "HOME",
        0x4b => "PGUP",
        0x4c => "DEL",
        0x4d => "END",
        0x4e => "PGDN",
        0x4f => "\u{2192}",
        0x50 => "\u{2190}",
        0x51 => "\u{2193}",
        0x52 => "\u{2191}",
        0x53 => "NUMLK",
        0x54 => "NUM /",
        0x55 => "NUM *",
        0x56 => "NUM -",
        0x57 => "NUM +",
        0x58 => "NUM ENT",
        0x63 => "NUM .",
        0x64 => "<",
        0x65 => "MENU",
        0xe0 => "CTRL",
        0xe1 => "SHIFT",
        0xe2 => "ALT",
        0xe3 => "WIN",
        0xe4 => "RCTRL",
        0xe5 => "RSHIFT",
        0xe6 => "ALTGR",
        0xe7 => "RWIN",
        // Letters A-Z (0x04-0x1d).
        0x04..=0x1d => return Some(((b'A' + (u - 0x04)) as char).to_string()),
        // F1-F12 (0x3a-0x45), F13-F24 (0x68-0x73).
        0x3a..=0x45 => return Some(format!("F{}", u - 0x3a + 1)),
        0x68..=0x73 => return Some(format!("F{}", u - 0x68 + 13)),
        // Numpad 1-9, 0 (0x59-0x62).
        0x59..=0x62 => return Some(format!("NUM {}", (u - 0x59 + 1) % 10)),
        _ => return None,
    };
    Some(s.to_string())
}

const MOD_NAMES: [(u8, &str); 8] = [
    (0x01, "CTRL"),
    (0x02, "SHIFT"),
    (0x04, "ALT"),
    (0x08, "WIN"),
    (0x10, "RCTRL"),
    (0x20, "RSHIFT"),
    (0x40, "ALTGR"),
    (0x80, "RWIN"),
];

/// (low, high, short name) in the order of the TS `CONSUMER` table.
const CONSUMER_NAMES: [(u8, u8, &str); 23] = [
    (0xb8, 0x00, "EJECT"),
    (0xb3, 0x00, "FF"),
    (0xb4, 0x00, "REW"),
    (0x6f, 0x00, "BRT+"),
    (0x70, 0x00, "BRT-"),
    (0xe9, 0x00, "VOL+"),
    (0xea, 0x00, "VOL-"),
    (0xe2, 0x00, "MUTE"),
    (0xb7, 0x00, "STOP"),
    (0xb6, 0x00, "PREV"),
    (0xb5, 0x00, "NEXT"),
    (0xcd, 0x00, "PLAY"),
    (0x2a, 0x02, "FAV"),
    (0x25, 0x02, "FWD"),
    (0x24, 0x02, "BACK"),
    (0x27, 0x02, "RFSH"),
    (0x26, 0x02, "STOP"),
    (0x23, 0x02, "WWW"),
    (0x21, 0x02, "SRCH"),
    (0x94, 0x01, "PC"),
    (0x83, 0x01, "MEDIA"),
    (0x92, 0x01, "CALC"),
    (0x8a, 0x01, "MAIL"),
];

const SYSTEM_NAMES: [(u8, u8, &str); 3] = [
    (0x01, 0x00, "POWER"),
    (0x02, 0x00, "SLEEP"),
    (0x04, 0x00, "WAKE"),
];

/// Mouse buttons, named as in the official configurator (which sends
/// 0x10 for Back and 0x08 for Forward).
const MOUSE_NAMES: [(u8, &str); 6] = [
    (0x01, "Left click"),
    (0x02, "Right click"),
    (0x03, "Left + right click"),
    (0x04, "Middle click"),
    (0x10, "Back"),
    (0x08, "Forward"),
];

fn hex(n: u8) -> String {
    format!("0x{n:02x}")
}

pub fn is_unbound(b: &KeyBinding) -> bool {
    b.page != KeyPage::Macro && b.usage_low == 0 && b.usage_high == 0 && b.modifiers == 0
}

/// Short readable label, e.g. "Ö", "Ctrl+C", "F13", "Volume up".
pub fn binding_label(b: &KeyBinding, set: LegendSet) -> String {
    if is_unbound(b) {
        return "\u{2014}".into();
    }
    match b.page {
        KeyPage::Keyboard => {
            let mut parts: Vec<String> = MOD_NAMES
                .iter()
                .filter(|(bit, _)| b.modifiers & bit != 0)
                .map(|(_, n)| n.to_string())
                .collect();
            if b.usage_low != 0 {
                parts.push(
                    by_usage(set, b.usage_low)
                        .map(|l| l.label)
                        .or_else(|| key_name(b.usage_low))
                        .unwrap_or_else(|| hex(b.usage_low)),
                );
            }
            parts.join("+")
        }
        KeyPage::Consumer | KeyPage::System => {
            let (lo, hi) = (b.usage_low, b.usage_high);
            if let Some((_, _, n)) = CONSUMER_NAMES.iter().find(|(l, h, _)| *l == lo && *h == hi) {
                return n.to_string();
            }
            if let Some((_, _, n)) = SYSTEM_NAMES.iter().find(|(l, h, _)| *l == lo && *h == hi) {
                return n.to_string();
            }
            format!("CC {}{}", hex(hi), &hex(lo)[2..])
        }
        KeyPage::Mouse if b.usage_high == nd75_protocol::keycodes::MOUSE_WHEEL => {
            match b.usage_low {
                0xff => "Scroll up".into(),
                0x01 => "Scroll down".into(),
                v => format!("Scroll {}", hex(v)),
            }
        }
        KeyPage::Mouse => match MOUSE_NAMES.iter().find(|(u, _)| *u == b.usage_low) {
            Some((_, n)) => n.to_string(),
            None => format!("Mouse {}", hex(b.usage_low)),
        },
        KeyPage::Macro => format!("Macro {}", b.usage_low as u16 + 1),
        KeyPage::TapSequence => {
            let tap = |u: u8| {
                if u == 0 {
                    "-".to_string()
                } else {
                    key_name(u).unwrap_or_else(|| hex(u))
                }
            };
            format!(
                "Taps {} {} {}",
                tap(b.usage_low),
                tap(b.usage_high),
                tap(b.modifiers)
            )
        }
    }
}

/// Raw description for the detail panel, e.g. "keyboard 0x04 mod 0x40" (as the TS `bindingRaw`).
pub fn binding_raw(b: &KeyBinding) -> String {
    let page = match b.page {
        KeyPage::Keyboard => "keyboard",
        KeyPage::Mouse => "mouse",
        KeyPage::Macro => "macro",
        KeyPage::TapSequence => "taps",
        _ => "consumer",
    };
    let mod_ = if b.modifiers != 0 {
        format!(" mod {}", hex(b.modifiers))
    } else {
        String::new()
    };
    match b.page {
        KeyPage::Keyboard | KeyPage::Mouse => format!("{page} {}{mod_}", hex(b.usage_low)),
        KeyPage::Macro => format!(
            "macro {} mode {} count {}",
            b.usage_low, b.usage_high, b.modifiers
        ),
        KeyPage::TapSequence => format!(
            "taps {} {} {}",
            hex(b.usage_low),
            hex(b.usage_high),
            hex(b.modifiers)
        ),
        _ => format!("{page} {}{}", hex(b.usage_high), &hex(b.usage_low)[2..]),
    }
}
