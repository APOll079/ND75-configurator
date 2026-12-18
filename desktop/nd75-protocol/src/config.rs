//! Port of `config.ts` (WRITE_CONFIG payloads). Screen language is NOT ported (it never worked).
use crate::packet::{apply_terminator, empty_packet};
use crate::Packet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemMode {
    Windows,
    Mac,
}

/// Local time fields; `bcd` picks the BCD encoding instead of plain bytes.
pub struct ClockTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub weekday: u8,
}

/// Two decimal digits in one byte: 47 -> 0x47. Mirrors the TS `toBCD`
/// (`parseInt(n.toString().padStart(2, '0'), 16) & 0xff`), so values over 99
/// wrap the same way.
fn to_bcd(n: u32) -> u8 {
    let v = u32::from_str_radix(&format!("{n:02}"), 16).unwrap_or(0);
    (v & 0xff) as u8
}

/// Time sync payload: `[3]` year-2000, `[4]` month (1-12), `[5]` day, `[6]` hour,
/// `[7]` minute, `[8]` second, `[10]` weekday (Sunday = 0), AA 55 at 62/63.
///
/// The TS has only the BCD encoding (what the official bundle sends), where
/// `timeSyncPayloadBCD` is an alias for `timeSyncPayload`. `bcd = true`
/// matches it byte for byte. `bcd = false` is a Rust-only variant that writes
/// each field as a plain number (minute 47 -> 0x2f); git history shows no such
/// encoder ever existed in the TS.
pub fn time_sync_payload(t: &ClockTime, bcd: bool) -> Packet {
    let enc = |n: u32| -> u8 {
        if bcd {
            to_bcd(n)
        } else {
            n.min(255) as u8
        }
    };
    let mut p = empty_packet();
    p[3] = enc(u32::from(t.year.saturating_sub(2000)));
    p[4] = enc(t.month.into());
    p[5] = enc(t.day.into());
    p[6] = enc(t.hour.into());
    p[7] = enc(t.minute.into());
    p[8] = enc(t.second.into());
    p[10] = enc(t.weekday.into());
    apply_terminator(&mut p);
    p
}

/// `[3]=0x10`, `[4]` level 1 minutes, `[5]` level 2 minutes (both 0..=255).
pub fn sleep_timer_payload(level1_min: u8, level2_min: u8) -> Packet {
    let mut p = empty_packet();
    p[3] = 0x10;
    p[4] = level1_min;
    p[5] = level2_min;
    apply_terminator(&mut p);
    p
}

/// `[3]=0x20`, `[4]` = 0 Windows / 1 Mac.
pub fn system_mode_payload(mode: SystemMode) -> Packet {
    let mut p = empty_packet();
    p[3] = 0x20;
    p[4] = match mode {
        SystemMode::Windows => 0,
        SystemMode::Mac => 1,
    };
    apply_terminator(&mut p);
    p
}

/// `[3]=0x30`, `[4]` = 1 when locked.
pub fn win_lock_payload(locked: bool) -> Packet {
    let mut p = empty_packet();
    p[3] = 0x30;
    p[4] = locked as u8;
    apply_terminator(&mut p);
    p
}
