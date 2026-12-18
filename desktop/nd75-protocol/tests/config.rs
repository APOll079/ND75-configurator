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
fn time_sync_payload_matches_official_bundle_byte_for_byte() {
    let p = time_sync_payload(&sample(), true);
    assert_eq!(p.len(), 64);
    assert_eq!(p[3], 0x26);
    assert_eq!(p[4], 0x05);
    assert_eq!(p[5], 0x24);
    assert_eq!(p[6], 0x13);
    assert_eq!(p[7], 0x05);
    assert_eq!(p[8], 0x30);
    assert_eq!(p[10], 0x00);
    assert_eq!(p[62], TERMINATOR_HI);
    assert_eq!(p[63], TERMINATOR_LO);
}

#[test]
fn time_sync_plain_variant_uses_plain_numbers() {
    let p = time_sync_payload(&sample(), false);
    assert_eq!(
        (p[3], p[4], p[5], p[6], p[7], p[8], p[10]),
        (26, 5, 24, 13, 5, 30, 0)
    );
    assert_eq!((p[62], p[63]), (0xaa, 0x55));
}

#[test]
fn bcd_packs_decimal_digits() {
    let t = ClockTime {
        year: 2026,
        month: 12,
        day: 31,
        hour: 23,
        minute: 47,
        second: 59,
        weekday: 6,
    };
    let p = time_sync_payload(&t, true);
    assert_eq!(
        (p[3], p[4], p[5], p[6], p[7], p[8], p[10]),
        (0x26, 0x12, 0x31, 0x23, 0x47, 0x59, 0x06)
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
