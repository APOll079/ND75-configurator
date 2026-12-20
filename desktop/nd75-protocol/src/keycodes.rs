//! Port of `keycodes.ts`: binding type, modifier bits and the KEY/CONSUMER/SYSTEM/MOUSE tables.

/// Logical binding category (NOT the wire byte; see keymap.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum KeyPage {
    #[default]
    Keyboard = 0x00,
    System = 0x01,
    Consumer = 0x02,
    /// `usage_high` 0 = button (`usage_low` is the button mask),
    /// `MOUSE_WHEEL` = scroll (`usage_low` 0xFF up, 0x01 down).
    Mouse = 0x03,
    /// Macro: `usage_low` = macro number, `usage_high` = run mode,
    /// `modifiers` = repeat count. Wire `[6, number, mode, count]`.
    Macro = 0x04,
    /// EXPERIMENTAL native three-tap (key kind 7, FIRMWARE_MAP_2 section 8.1):
    /// `usage_low`, `usage_high` and `modifiers` hold the three HID usages
    /// tapped in order (0 = empty tap). Wire `[7, u1, u2, u3]`. Not yet run
    /// on hardware.
    TapSequence = 0x05,
}

/// `usage_high` of a mouse binding that scrolls instead of clicking.
pub const MOUSE_WHEEL: u8 = 0x03;

/// What a key sends. `modifiers` is the Modifier bitfield (0 = none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct KeyBinding {
    pub page: KeyPage,
    pub usage_low: u8,
    pub usage_high: u8,
    pub modifiers: u8,
}

impl KeyBinding {
    pub const fn key(usage: u8) -> Self {
        Self {
            page: KeyPage::Keyboard,
            usage_low: usage,
            usage_high: 0,
            modifiers: 0,
        }
    }
    pub const fn unbound() -> Self {
        Self {
            page: KeyPage::Keyboard,
            usage_low: 0,
            usage_high: 0,
            modifiers: 0,
        }
    }
    /// Keyboard key with a modifier bitfield (see [`modifier`]).
    pub const fn key_with(usage: u8, modifiers: u8) -> Self {
        Self {
            page: KeyPage::Keyboard,
            usage_low: usage,
            usage_high: 0,
            modifiers,
        }
    }
    /// Consumer-control usage as `high << 8 | low` (see [`consumer`]).
    pub const fn consumer(usage: u16) -> Self {
        Self {
            page: KeyPage::Consumer,
            usage_low: (usage & 0xff) as u8,
            usage_high: (usage >> 8) as u8,
            modifiers: 0,
        }
    }
    /// System-control usage as `high << 8 | low` (see [`system`]).
    pub const fn system(usage: u16) -> Self {
        Self {
            page: KeyPage::System,
            usage_low: (usage & 0xff) as u8,
            usage_high: (usage >> 8) as u8,
            modifiers: 0,
        }
    }
    /// Mouse button (see [`mouse`]).
    pub const fn mouse(button: u8) -> Self {
        Self {
            page: KeyPage::Mouse,
            usage_low: button,
            usage_high: 0,
            modifiers: 0,
        }
    }
}

pub mod modifier {
    pub const CTRL_L: u8 = 0x01;
    pub const SHIFT_L: u8 = 0x02;
    pub const ALT_L: u8 = 0x04;
    pub const WIN_L: u8 = 0x08;
    pub const CTRL_R: u8 = 0x10;
    pub const SHIFT_R: u8 = 0x20;
    pub const ALT_R: u8 = 0x40;
    pub const WIN_R: u8 = 0x80;
}

/// Standard HID keyboard/keypad usage codes (`KEY` in keycodes.ts).
pub mod key {
    pub const NONE: u8 = 0x00;
    pub const A: u8 = 0x04;
    pub const B: u8 = 0x05;
    pub const C: u8 = 0x06;
    pub const D: u8 = 0x07;
    pub const E: u8 = 0x08;
    pub const F: u8 = 0x09;
    pub const G: u8 = 0x0a;
    pub const H: u8 = 0x0b;
    pub const I: u8 = 0x0c;
    pub const J: u8 = 0x0d;
    pub const K: u8 = 0x0e;
    pub const L: u8 = 0x0f;
    pub const M: u8 = 0x10;
    pub const N: u8 = 0x11;
    pub const O: u8 = 0x12;
    pub const P: u8 = 0x13;
    pub const Q: u8 = 0x14;
    pub const R: u8 = 0x15;
    pub const S: u8 = 0x16;
    pub const T: u8 = 0x17;
    pub const U: u8 = 0x18;
    pub const V: u8 = 0x19;
    pub const W: u8 = 0x1a;
    pub const X: u8 = 0x1b;
    pub const Y: u8 = 0x1c;
    pub const Z: u8 = 0x1d;
    pub const NUM1: u8 = 0x1e;
    pub const NUM2: u8 = 0x1f;
    pub const NUM3: u8 = 0x20;
    pub const NUM4: u8 = 0x21;
    pub const NUM5: u8 = 0x22;
    pub const NUM6: u8 = 0x23;
    pub const NUM7: u8 = 0x24;
    pub const NUM8: u8 = 0x25;
    pub const NUM9: u8 = 0x26;
    pub const NUM0: u8 = 0x27;
    pub const ENTER: u8 = 0x28;
    pub const ESCAPE: u8 = 0x29;
    pub const BACKSPACE: u8 = 0x2a;
    pub const TAB: u8 = 0x2b;
    pub const SPACE: u8 = 0x2c;
    pub const MINUS: u8 = 0x2d;
    pub const EQUAL: u8 = 0x2e;
    pub const LEFT_BRACKET: u8 = 0x2f;
    pub const RIGHT_BRACKET: u8 = 0x30;
    pub const BACKSLASH: u8 = 0x31;
    pub const SEMICOLON: u8 = 0x33;
    pub const QUOTE: u8 = 0x34;
    pub const GRAVE: u8 = 0x35;
    pub const COMMA: u8 = 0x36;
    pub const PERIOD: u8 = 0x37;
    pub const SLASH: u8 = 0x38;
    pub const CAPS_LOCK: u8 = 0x39;
    pub const F1: u8 = 0x3a;
    pub const F2: u8 = 0x3b;
    pub const F3: u8 = 0x3c;
    pub const F4: u8 = 0x3d;
    pub const F5: u8 = 0x3e;
    pub const F6: u8 = 0x3f;
    pub const F7: u8 = 0x40;
    pub const F8: u8 = 0x41;
    pub const F9: u8 = 0x42;
    pub const F10: u8 = 0x43;
    pub const F11: u8 = 0x44;
    pub const F12: u8 = 0x45;
    pub const PRINT_SCREEN: u8 = 0x46;
    pub const SCROLL_LOCK: u8 = 0x47;
    pub const PAUSE: u8 = 0x48;
    pub const INSERT: u8 = 0x49;
    pub const HOME: u8 = 0x4a;
    pub const PAGE_UP: u8 = 0x4b;
    pub const DELETE: u8 = 0x4c;
    pub const END: u8 = 0x4d;
    pub const PAGE_DOWN: u8 = 0x4e;
    pub const RIGHT: u8 = 0x4f;
    pub const LEFT: u8 = 0x50;
    pub const DOWN: u8 = 0x51;
    pub const UP: u8 = 0x52;
    pub const NUM_LOCK: u8 = 0x53;
    pub const NUMPAD_DIVIDE: u8 = 0x54;
    pub const NUMPAD_MULTIPLY: u8 = 0x55;
    pub const NUMPAD_MINUS: u8 = 0x56;
    pub const NUMPAD_PLUS: u8 = 0x57;
    pub const NUMPAD_ENTER: u8 = 0x58;
    pub const NUMPAD1: u8 = 0x59;
    pub const NUMPAD2: u8 = 0x5a;
    pub const NUMPAD3: u8 = 0x5b;
    pub const NUMPAD4: u8 = 0x5c;
    pub const NUMPAD5: u8 = 0x5d;
    pub const NUMPAD6: u8 = 0x5e;
    pub const NUMPAD7: u8 = 0x5f;
    pub const NUMPAD8: u8 = 0x60;
    pub const NUMPAD9: u8 = 0x61;
    pub const NUMPAD0: u8 = 0x62;
    pub const NUMPAD_DOT: u8 = 0x63;
    pub const LEFT_CTRL: u8 = 0xe0;
    pub const LEFT_SHIFT: u8 = 0xe1;
    pub const LEFT_ALT: u8 = 0xe2;
    pub const LEFT_WIN: u8 = 0xe3;
    pub const RIGHT_CTRL: u8 = 0xe4;
    pub const RIGHT_SHIFT: u8 = 0xe5;
    pub const RIGHT_ALT: u8 = 0xe6;
    pub const RIGHT_WIN: u8 = 0xe7;
}

/// `CONSUMER` in keycodes.ts, as `high << 8 | low`.
pub mod consumer {
    pub const VOLUME_UP: u16 = 0x00e9;
    pub const VOLUME_DOWN: u16 = 0x00ea;
    pub const MUTE: u16 = 0x00e2;
    pub const STOP: u16 = 0x00b7;
    pub const PREVIOUS_TRACK: u16 = 0x00b6;
    pub const NEXT_TRACK: u16 = 0x00b5;
    pub const PLAY_PAUSE: u16 = 0x00cd;
    pub const FAVORITES: u16 = 0x022a;
    pub const FORWARD: u16 = 0x0225;
    pub const BACK: u16 = 0x0224;
    pub const REFRESH: u16 = 0x0227;
    pub const BROWSER_HOME: u16 = 0x0223;
    pub const SEARCH: u16 = 0x0221;
    pub const LAUNCH_COMPUTER: u16 = 0x0194;
    pub const LAUNCH_MEDIA_PLAYER: u16 = 0x0183;
    pub const CALCULATOR: u16 = 0x0192;
    pub const MAIL: u16 = 0x018a;
}

/// `SYSTEM` in keycodes.ts, as `high << 8 | low`.
pub mod system {
    pub const POWER: u16 = 0x0001;
    pub const SLEEP: u16 = 0x0002;
    pub const WAKE: u16 = 0x0004;
}

/// Mouse button codes (`MOUSE` in keycodes.ts).
pub mod mouse {
    pub const LEFT: u8 = 0x01;
    pub const RIGHT: u8 = 0x02;
    pub const MIDDLE: u8 = 0x04;
    pub const BUTTON4: u8 = 0x08;
    pub const BUTTON5: u8 = 0x10;
    /// Wheel values (with `MOUSE_WHEEL`), as the official configurator sends them.
    pub const SCROLL_UP: u8 = 0xff;
    pub const SCROLL_DOWN: u8 = 0x01;
}
