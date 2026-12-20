//! Live stream against the fake keyboard only.
use nd75_protocol::fake::FakeNd75;
use nd75_protocol::live::CONFIG_GUARD;
use nd75_protocol::Nd75Device;
use std::time::Duration;

fn live_device() -> (
    Nd75Device,
    std::sync::Arc<std::sync::Mutex<nd75_protocol::fake::FakeState>>,
) {
    let (c, s, st) = FakeNd75::with_live();
    (Nd75Device::new(c, Some(s)), st)
}

#[test]
fn a_frame_reaches_the_fake_with_the_documented_steps() {
    let (mut d, st) = live_device();
    assert!(d.live_frame(&[(1, [10, 20, 30]), (2, [1, 2, 3])]).unwrap());
    let s = st.lock().unwrap();
    assert_eq!(s.ops, vec![0x20, 0x02]);
    assert_eq!(s.live_frames.len(), 1);
    assert_eq!(s.live_frames[0][0], (1, [10, 20, 30]));
    assert_eq!(s.live_frames[0][1], (2, [1, 2, 3]));
    assert!(s.violations.is_empty(), "{:?}", s.violations);
    assert!(!s.in_data_phase());
    assert!(d.live_active());
}

#[test]
fn frames_closer_than_the_minimum_gap_are_skipped() {
    let (mut d, st) = live_device();
    let start = std::time::Instant::now();
    assert!(d.live_frame(&[(1, [1, 1, 1])]).unwrap());
    // The gap runs from the start of a frame. Where the timer is coarse
    // (Windows sleeps in steps of about 15 ms) one frame can outlast it, and
    // then the next one is rightly sent.
    if start.elapsed() >= nd75_protocol::live::MIN_GAP {
        return;
    }
    assert!(!d.live_frame(&[(1, [2, 2, 2])]).unwrap());
    assert_eq!(st.lock().unwrap().live_frames.len(), 1);
}

#[test]
fn bad_frames_send_nothing() {
    let (mut d, st) = live_device();
    assert!(d.live_frame(&[(0, [0; 3])]).is_err());
    assert!(d.live_frame(&[]).is_err());
    assert!(st.lock().unwrap().ops.is_empty());
}

#[test]
fn config_writes_are_refused_for_six_seconds_after_a_frame() {
    let (mut d, st) = live_device();
    d.live_frame(&[(1, [1, 1, 1])]).unwrap();
    let before = st.lock().unwrap().ops.len();
    assert!(d.write_config(&[0; 64]).is_err());
    assert!(d.read_perkey().is_err());
    assert_eq!(st.lock().unwrap().ops.len(), before);
    d.live_backdate(CONFIG_GUARD + Duration::from_millis(1));
    d.read_perkey().unwrap();
    assert!(st.lock().unwrap().violations.is_empty());
}

#[test]
fn stale_stream_stops_by_itself() {
    let (mut d, _st) = live_device();
    d.live_frame(&[(1, [1, 1, 1])]).unwrap();
    assert!(!d.live_tick());
    d.live_backdate(Duration::from_millis(1500));
    assert!(d.live_tick());
    assert!(!d.live_active());
    assert!(!d.live_tick());
}

#[test]
fn the_plain_fake_still_flags_the_live_opcode() {
    let (c, s, st) = FakeNd75::new();
    let mut d = Nd75Device::new(c, Some(s));
    d.live_frame(&[(1, [1, 1, 1])]).unwrap();
    assert!(!st.lock().unwrap().violations.is_empty());
}

#[test]
fn the_fake_flags_a_config_write_right_after_a_frame() {
    use nd75_protocol::packet::command_packet_param;
    let (mut c, _s, st) = FakeNd75::with_live();
    c.send_feature(&command_packet_param(0x20, 1)).unwrap();
    c.receive_feature().unwrap();
    c.send_feature(&[0; 64]).unwrap();
    c.send_feature(&command_packet_param(0x13, 1)).unwrap();
    assert_eq!(st.lock().unwrap().violations.len(), 1);
}
