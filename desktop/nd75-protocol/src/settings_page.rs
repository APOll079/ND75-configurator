//! The 1-packet settings page (`04 16` read, `04 17` write). Only byte `[8]`
//! (key debounce preset) is ever changed; every other byte is kept.
use crate::packet::{apply_terminator, empty_packet};
use crate::{Error, Packet, Result};

pub const DEBOUNCE_BYTE: usize = 8;
pub const DEBOUNCE_DEFAULT: u8 = 2;
pub const DEBOUNCE_MAX: u8 = 5;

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

/// The page to write for `preset`, from the page just read. An all-0xFF or
/// all-zero page starts from the factory page. Anything else must end in
/// AA 55, or nothing is written.
pub fn with_debounce(read: &Packet, preset: u8) -> Result<Packet> {
    if !(1..=DEBOUNCE_MAX).contains(&preset) {
        return Err(Error::Unexpected(format!("no debounce preset {preset}")));
    }
    let mut page = if read.iter().all(|&b| b == 0xff) || read.iter().all(|&b| b == 0) {
        factory_settings_page()
    } else if read[62] == 0xaa && read[63] == 0x55 {
        *read
    } else {
        return Err(Error::Unexpected(
            "the settings page read back looks wrong, so nothing was written".into(),
        ));
    };
    page[DEBOUNCE_BYTE] = preset;
    apply_terminator(&mut page);
    Ok(page)
}
