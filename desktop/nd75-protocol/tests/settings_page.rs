use nd75_protocol::fake::FakeNd75;
use nd75_protocol::settings_page::*;
use nd75_protocol::{Nd75Device, Packet};

fn device() -> (
    Nd75Device,
    std::sync::Arc<std::sync::Mutex<nd75_protocol::fake::FakeState>>,
) {
    let (c, s, st) = FakeNd75::new();
    (Nd75Device::new(c, Some(s)), st)
}

#[test]
fn battery_bucket_and_nack() {
    let (mut d, st) = device();
    assert_eq!(d.battery_level().unwrap(), Some(4));
    st.lock().unwrap().battery = 0;
    assert_eq!(d.battery_level().unwrap(), Some(0));
    st.lock().unwrap().battery = 9;
    assert_eq!(d.battery_level().unwrap(), None);
    // Only 0xF6 went out: no begin, no END.
    assert_eq!(st.lock().unwrap().ops, vec![0xf6; 3]);
}

#[test]
fn factory_page_reads_as_default() {
    let (mut d, _) = device();
    assert_eq!(d.debounce().unwrap(), 2);
    let p = factory_settings_page();
    assert_eq!((p[6], p[8], p[62], p[63]), (2, 2, 0xaa, 0x55));
    assert_eq!(p.iter().filter(|&&b| b != 0).count(), 4);
}

#[test]
fn set_debounce_keeps_every_other_byte() {
    let (mut d, st) = device();
    let mut page: Packet = [0; 64];
    for (i, b) in page.iter_mut().enumerate().take(62) {
        *b = (i as u8).wrapping_mul(7) | 1;
    }
    page[8] = 2;
    page[62] = 0xaa;
    page[63] = 0x55;
    st.lock().unwrap().settings = page;
    assert_eq!(d.set_debounce(4).unwrap(), 4);
    let s = st.lock().unwrap();
    let mut want = page;
    want[8] = 4;
    assert_eq!(s.settings, want);
    assert_eq!(s.settings_writes, 1);
    // begin, read, end, begin, write, end, begin, read, end: no stray opcodes.
    assert_eq!(
        s.ops,
        vec![0x18, 0x16, 0x02, 0x18, 0x17, 0x02, 0x18, 0x16, 0x02]
    );
}

#[test]
fn invalid_page_is_refused_and_not_written() {
    let (mut d, st) = device();
    let mut bad: Packet = [0x11; 64];
    bad[62] = 0;
    st.lock().unwrap().settings = bad;
    assert!(d.set_debounce(3).is_err());
    let s = st.lock().unwrap();
    assert_eq!(s.settings_writes, 0);
    assert_eq!(s.settings, bad);
    assert!(!s.ops.contains(&0x17));
}

#[test]
fn blank_pages_start_from_factory() {
    for fill in [0u8, 0xff] {
        let page = with_debounce(&[fill; 64], 5).unwrap();
        let mut want = factory_settings_page();
        want[8] = 5;
        assert_eq!(page, want);
    }
    assert!(with_debounce(&factory_settings_page(), 0).is_err());
    assert!(with_debounce(&factory_settings_page(), 6).is_err());
}

#[test]
fn preset_zero_means_default() {
    let mut p = factory_settings_page();
    p[8] = 0;
    assert_eq!(debounce_preset(&p), 2);
    p[8] = 3;
    assert_eq!(debounce_preset(&p), 3);
}

#[test]
fn set_sleep_changes_only_byte_six() {
    let (mut d, st) = device();
    let mut page: Packet = [0; 64];
    for (i, b) in page.iter_mut().enumerate().take(62) {
        *b = (i as u8).wrapping_mul(7) | 1;
    }
    page[6] = 2;
    page[62] = 0xaa;
    page[63] = 0x55;
    st.lock().unwrap().settings = page;
    assert_eq!(d.sleep().unwrap(), 2);
    assert_eq!(d.set_sleep(0).unwrap(), 0);
    assert_eq!(d.sleep().unwrap(), 0);
    let s = st.lock().unwrap();
    let mut want = page;
    want[6] = 0;
    assert_eq!(s.settings, want);
    assert_eq!(s.settings_writes, 1);
    assert!(!s.ops.contains(&0x28) && !s.ops.contains(&0x38) && !s.ops.contains(&0x20));
}

#[test]
fn sleep_invalid_page_or_preset_is_refused() {
    let (mut d, st) = device();
    assert!(d.set_sleep(4).is_err());
    let mut bad: Packet = [0x11; 64];
    bad[63] = 0;
    st.lock().unwrap().settings = bad;
    assert!(d.set_sleep(1).is_err());
    let s = st.lock().unwrap();
    assert_eq!(s.settings_writes, 0);
    assert_eq!(s.settings, bad);
}

#[test]
fn sleep_blank_pages_start_from_factory_and_values_above_three_read_as_default() {
    for fill in [0u8, 0xff] {
        let page = with_sleep(&[fill; 64], 3).unwrap();
        let mut want = factory_settings_page();
        want[6] = 3;
        assert_eq!(page, want);
    }
    let mut p = factory_settings_page();
    for (raw, shown) in [(0, 0), (1, 1), (3, 3), (4, 2), (255, 2)] {
        p[6] = raw;
        assert_eq!(sleep_preset(&p), shown);
    }
}

#[test]
fn set_flag_changes_only_its_byte() {
    let (mut d, st) = device();
    let before = st.lock().unwrap().settings;
    let got = d.set_flag(Flag::FnLatch, true).unwrap();
    assert_eq!(got, [false, true, false, false]);
    let s = st.lock().unwrap();
    let mut want = before;
    want[5] = 1;
    assert_eq!(s.settings, want);
    assert_eq!(s.settings_writes, 1);
    assert!(!s.ops.contains(&0x28) && !s.ops.contains(&0x38) && !s.ops.contains(&0x20));
}
