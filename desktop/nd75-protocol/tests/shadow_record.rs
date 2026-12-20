//! Over USB the device keeps a saved copy of what it reads and writes; the
//! 2.4G mode serves its reads from that copy.
use nd75_protocol::device::Nd75Device;
use nd75_protocol::rgb::{encode_rgb_state, DEFAULT_RGB_STATE};
use nd75_protocol::shadow::Shadow;
use nd75_protocol::transport::MockTransport;

#[test]
fn a_usb_write_is_saved_for_2g4() {
    let dir = std::env::temp_dir().join(format!("nd75-rec-{}", std::process::id()));
    let path = dir.join("shadow.bin");
    let mut d = Nd75Device::new(Box::new(MockTransport::new()), None);
    d.set_shadow(Shadow::load(path.clone()));
    d.set_rgb_state(&DEFAULT_RGB_STATE).unwrap();
    let saved = Shadow::load(path);
    assert_eq!(
        saved.get(0x12).unwrap(),
        &[encode_rgb_state(&DEFAULT_RGB_STATE)]
    );
    let _ = std::fs::remove_dir_all(dir);
}
