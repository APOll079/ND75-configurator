//! Port of `config.ts` (WRITE_CONFIG payloads). Screen language is NOT ported (it never worked).
use crate::packet::{apply_terminator, empty_packet};
use crate::Packet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemMode {
    Windows,
    Mac,
}

/// Local time fields for `time_sync_payload`.
pub struct ClockTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub weekday: u8,
}

/// Time sync payload, as the official configurator builds it: `[1]=0x01`,
/// `[2]=0x5A`, then plain numbers: `[3]` year-2000, `[4]` month (1-12),
/// `[5]` day, `[6]` hour, `[7]` minute, `[8]` second, `[10]` weekday
/// (Sunday = 0), AA 55 at 62/63.
pub fn time_sync_payload(t: &ClockTime) -> Packet {
    let mut p = empty_packet();
    p[1] = 0x01;
    p[2] = 0x5a;
    p[3] = t.year.saturating_sub(2000).min(255) as u8;
    p[4] = t.month;
    p[5] = t.day;
    p[6] = t.hour;
    p[7] = t.minute;
    p[8] = t.second;
    p[10] = t.weekday;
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

/// `[3]=0x20`, `[4]` = 0 Windows / 1 Mac. The keyboard ignores it (checked on
/// hardware); the OS mode is set from its own screen menu. Not used by the app.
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
