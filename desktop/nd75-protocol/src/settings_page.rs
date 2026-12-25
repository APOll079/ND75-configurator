//! The 1-packet settings page (`04 16` read, `04 17` write). Only byte `[8]`
//! (key debounce preset) or byte `[6]` (idle/sleep preset) is changed at a
//! time; every other byte is kept.
use crate::packet::{apply_terminator, empty_packet};
use crate::{Error, Packet, Result};

pub const DEBOUNCE_BYTE: usize = 8;
pub const DEBOUNCE_DEFAULT: u8 = 2;
pub const DEBOUNCE_MAX: u8 = 5;
pub const SLEEP_BYTE: usize = 6;
pub const SLEEP_DEFAULT: u8 = 2;
pub const SLEEP_MAX: u8 = 3;

/// What the keyboard holds when never configured: zeros except `[6]=2`,
/// `[8]=2` and AA 55 at the end.
pub fn factory_settings_page() -> Packet {
    let mut p = empty_packet();
    p[6] = 2;
    p[DEBOUNCE_BYTE] = DEBOUNCE_DEFAULT;
    apply_terminator(&mut p);
    p
}

/// The preset (1..=5) stored in a page; 0 means the default.
pub fn debounce_preset(page: &Packet) -> u8 {
    match page[DEBOUNCE_BYTE] {
        n @ 1..=DEBOUNCE_MAX => n,
        _ => DEBOUNCE_DEFAULT,
    }
}

/// The page to write for debounce `preset`, from the page just read. An all-0xFF or
/// all-zero page starts from the factory page. Anything else must end in
/// AA 55, or nothing is written.
pub fn with_debounce(read: &Packet, preset: u8) -> Result<Packet> {
    if !(1..=DEBOUNCE_MAX).contains(&preset) {
        return Err(Error::Unexpected(format!("no debounce preset {preset}")));
    }
    let mut page = editable_page(read)?;
    page[DEBOUNCE_BYTE] = preset;
    apply_terminator(&mut page);
    Ok(page)
}

/// The sleep preset (0 = off, 1..=3) stored in a page. The keyboard treats
/// anything above 3 as the default 2.
pub fn sleep_preset(page: &Packet) -> u8 {
    match page[SLEEP_BYTE] {
        n @ 0..=SLEEP_MAX => n,
        _ => SLEEP_DEFAULT,
    }
}

/// The page to write for sleep `preset` (0..=3), from the page just read.
pub fn with_sleep(read: &Packet, preset: u8) -> Result<Packet> {
    if preset > SLEEP_MAX {
        return Err(Error::Unexpected(format!("no sleep preset {preset}")));
    }
    let mut page = editable_page(read)?;
    page[SLEEP_BYTE] = preset;
    apply_terminator(&mut page);
    Ok(page)
}

/// On/off options kept in single bytes of the settings page (static RE of
/// firmware V1.01, see docs/FIRMWARE_NOTES.md). Block Alt+Tab / Alt+F4 are
/// confirmed on hardware (Right Alt); the other two are not yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    /// `[2]`: block Alt+Tab (lasts until the keyboard loses power).
    BlockAltTab,
    /// `[3]`: block Alt+F4 (lasts until the keyboard loses power).
    BlockAltF4,
    /// `[4]`: drop the Windows and Menu keys (Windows mode only).
    WinLock,
    /// `[5]`: a press of Fn latches it on and off.
    FnLatch,
}

impl Flag {
    pub const ALL: [Flag; 4] = [
        Flag::WinLock,
        Flag::FnLatch,
        Flag::BlockAltTab,
        Flag::BlockAltF4,
    ];

    pub fn byte(self) -> usize {
        match self {
            Flag::BlockAltTab => 2,
            Flag::BlockAltF4 => 3,
            Flag::WinLock => 4,
            Flag::FnLatch => 5,
        }
    }
}

/// Which flags a page has switched on.
pub fn flags(page: &Packet) -> [bool; 4] {
    Flag::ALL.map(|f| page[f.byte()] != 0)
}

/// The page to write with `flag` set to `on`, from the page just read.
/// Writes exactly 0 or 1 so no other bit of the byte is touched.
pub fn with_flag(read: &Packet, flag: Flag, on: bool) -> Result<Packet> {
    let mut page = editable_page(read)?;
    page[flag.byte()] = on as u8;
    apply_terminator(&mut page);
    Ok(page)
}

/// Power lost while the page was written leaves 0xFF in it, or no end marker.
/// A blank page is a new keyboard's, not a damaged one.
pub fn damaged(page: &Packet) -> bool {
    !page.iter().all(|&b| b == 0) && (page[62..] == [0xff, 0xff] || page[..9].contains(&0xff))
}

fn editable_page(read: &Packet) -> Result<Packet> {
    let page = if read.iter().all(|&b| b == 0xff) || read.iter().all(|&b| b == 0) {
        factory_settings_page()
    } else if read[62] == 0xaa && read[63] == 0x55 {
        *read
    } else {
        return Err(Error::Unexpected(
            "the settings page read back looks wrong, so nothing was written".into(),
        ));
    };
    Ok(page)
}

#[cfg(test)]
mod flag_tests {
    use super::*;

    #[test]
    fn flag_changes_only_its_byte() {
        let mut read = factory_settings_page();
        read[1] = 1;
        let w = with_flag(&read, Flag::WinLock, true).unwrap();
        for i in 0..64 {
            if i == 4 {
                assert_eq!(w[i], 1);
            } else {
                assert_eq!(w[i], read[i], "byte {i}");
            }
        }
        assert_eq!(flags(&w), [true, false, false, false]);
        let back = with_flag(&w, Flag::WinLock, false).unwrap();
        assert_eq!(back, read);
    }

    #[test]
    fn each_flag_has_its_byte() {
        let base = factory_settings_page();
        for f in Flag::ALL {
            let w = with_flag(&base, f, true).unwrap();
            assert_eq!(w[f.byte()], 1);
            assert_eq!(flags(&w).iter().filter(|&&b| b).count(), 1);
        }
    }

    #[test]
    fn bad_page_is_refused() {
        let mut bad = factory_settings_page();
        bad[63] = 0;
        assert!(with_flag(&bad, Flag::FnLatch, true).is_err());
    }
}
