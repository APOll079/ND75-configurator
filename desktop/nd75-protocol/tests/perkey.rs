use nd75_protocol::fake::FakeNd75;
use nd75_protocol::perkey::*;
use nd75_protocol::Nd75Device;

fn device() -> (
    Nd75Device,
    std::sync::Arc<std::sync::Mutex<nd75_protocol::fake::FakeState>>,
) {
    let (c, s, st) = FakeNd75::new();
    (Nd75Device::new(c, Some(s)), st)
}

#[test]
fn read_of_a_fresh_keyboard_is_empty() {
    let (mut d, st) = device();
    let page = d.read_perkey().unwrap();
    assert!(decode_perkey(&page)
        .iter()
        .enumerate()
        .all(|(s, c)| s == 0 || c.is_none()));
    assert_eq!(st.lock().unwrap().ops, vec![0x18, 0x22, 0x02]);
}

#[test]
fn set_perkey_writes_slot_bytes_verifies_and_keeps_the_rest() {
    let (mut d, st) = device();
    let mut keep = blank_perkey();
    keep[4][0..4].copy_from_slice(&[64, 9, 9, 9]); // slot 64 already lit
    st.lock().unwrap().perkey = keep;
    let after = d
        .set_perkey(&[(1, Some([255, 0, 0])), (13, Some([0, 1, 2]))])
        .unwrap();
    let s = st.lock().unwrap();
    assert_eq!(s.perkey, after);
    assert_eq!(s.perkey_writes, 1);
    assert_eq!(&s.perkey[0][4..8], &[1, 255, 0, 0]);
    assert_eq!(&s.perkey[0][52..56], &[13, 0, 1, 2]);
    assert_eq!(&s.perkey[4][0..4], &[64, 9, 9, 9]);
    // begin, read, end, begin, write, end, begin, read (verify), end.
    assert_eq!(
        s.ops,
        vec![0x18, 0x22, 0x02, 0x18, 0x23, 0x02, 0x18, 0x22, 0x02]
    );
    for bad in [0x20u8, 0x38, 0x28, 0x15] {
        assert!(!s.ops.contains(&bad));
    }
}

#[test]
fn clearing_a_slot_zeroes_it() {
    let (mut d, st) = device();
    d.set_perkey(&[(2, Some([5, 5, 5]))]).unwrap();
    d.set_perkey(&[(2, None)]).unwrap();
    let s = st.lock().unwrap();
    assert_eq!(&s.perkey[0][8..12], &[0; 4]);
    assert_eq!(s.perkey_writes, 2);
}
