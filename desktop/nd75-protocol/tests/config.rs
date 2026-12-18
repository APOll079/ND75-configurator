use nd75_protocol::commands::{TERMINATOR_HI, TERMINATOR_LO};
use nd75_protocol::config::*;

fn sample() -> ClockTime {
    // May 24 2026 13:05:30, Sunday
    ClockTime {
        year: 2026,
        month: 5,
        day: 24,
        hour: 13,
        minute: 5,
        second: 30,
        weekday: 0,
    }
}

#[test]
fn time_sync_payload_matches_official_bundle() {
    let p = time_sync_payload(&sample());
    assert_eq!(p.len(), 64);
    assert_eq!((p[0], p[1], p[2]), (0x00, 0x01, 0x5a));
    assert_eq!(
        (p[3], p[4], p[5], p[6], p[7], p[8], p[9], p[10]),
        (26, 5, 24, 13, 5, 30, 0, 0)
    );
    assert_eq!(p[62], TERMINATOR_HI);
    assert_eq!(p[63], TERMINATOR_LO);
}

#[test]
fn time_sync_uses_plain_numbers() {
    let t = ClockTime {
        year: 2026,
        month: 12,
        day: 31,
        hour: 23,
        minute: 47,
        second: 59,
        weekday: 6,
    };
    let p = time_sync_payload(&t);
    assert_eq!(
        (p[3], p[4], p[5], p[6], p[7], p[8], p[10]),
        (26, 12, 31, 23, 47, 59, 6)
    );
}

#[test]
fn system_mode_payload_writes_mode_at_4() {
    let mac = system_mode_payload(SystemMode::Mac);
    assert_eq!((mac[3], mac[4]), (0x20, 1));
    let win = system_mode_payload(SystemMode::Windows);
    assert_eq!((win[3], win[4]), (0x20, 0));
}

#[test]
fn sleep_timer_payload_layout() {
    let p = sleep_timer_payload(5, 255);
    assert_eq!((p[3], p[4], p[5]), (0x10, 5, 255));
    assert_eq!((p[62], p[63]), (0xaa, 0x55));
}

#[test]
fn win_lock_payload_toggles_byte_4() {
    let off = win_lock_payload(false);
    assert_eq!((off[3], off[4]), (0x30, 0));
    assert_eq!(win_lock_payload(true)[4], 1);
}
