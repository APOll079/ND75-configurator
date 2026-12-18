//! The fake keyboard follows the firmware's own rules (found by reverse
//! engineering), so these tests catch what a plain mock would let through.
use nd75_protocol::commands::{op, KEYMAP_PACKET_COUNT};
use nd75_protocol::fake::{default_base_layer, FakeNd75, FakeState, FORBIDDEN_OPS};
use nd75_protocol::keycodes::key;
use nd75_protocol::keymap::*;
use nd75_protocol::packet::{command_packet, command_packet_param, empty_packet};
use nd75_protocol::rgb::DEFAULT_RGB_STATE;
use nd75_protocol::{KeyBinding, Layer, Nd75Device};
use std::sync::{Arc, Mutex};

type Shared = Arc<Mutex<FakeState>>;

fn device() -> (Nd75Device, Shared) {
    let (c, s, st) = FakeNd75::new();
    (Nd75Device::new(c, Some(s)), st)
}

#[test]
fn every_device_call_stays_inside_the_allowed_opcodes() {
    let (mut d, st) = device();
    d.firmware_version().unwrap();
    d.battery_level().unwrap();
    let page = d.read_settings_page().unwrap();
    d.write_settings_page(&page).unwrap();
    d.set_debounce(1).unwrap();
    d.set_sleep(1).unwrap();
    let base = d.read_keymap_raw(Layer::Base).unwrap();
    d.write_keymap_raw(Layer::Base, &base).unwrap();
    let fnl = d.read_keymap_raw(Layer::Fn).unwrap();
    d.write_keymap_raw(Layer::Fn, &fnl).unwrap();
    let perkey = d.read_perkey().unwrap();
    d.write_perkey(&perkey).unwrap();
    d.read_rgb_state().unwrap();
    d.set_rgb_state(&DEFAULT_RGB_STATE).unwrap();
    d.write_macros(&[empty_packet(); 2]).unwrap();
    d.read_macros().unwrap();
    d.write_config(&empty_packet()).unwrap();
    d.upload_image(
        &vec![0; nd75_protocol::tft::FRAME_BYTES],
        &[0],
        &mut |_, _| {},
    )
    .unwrap();
    let s = st.lock().unwrap();
    assert!(s.violations.is_empty(), "{:?}", s.violations);
    assert!(s.ops.iter().all(|o| !FORBIDDEN_OPS.contains(o)));
    assert!(!s.in_data_phase());
}

#[test]
fn the_fake_flags_forbidden_traffic() {
    let (mut c, _s, st) = FakeNd75::new();
    for opcode in FORBIDDEN_OPS {
        c.send_feature(&command_packet(opcode)).unwrap();
    }
    let mut magic = empty_packet();
    magic[..8].copy_from_slice(&[0xAA, 0x42, 0x89, 0x5A, 0xFF, 0x71, 0x62, 0xCC]);
    c.send_feature(&magic).unwrap();
    c.send_feature(&command_packet_param(op::WRITE_MACROS, 49))
        .unwrap();
    assert_eq!(st.lock().unwrap().violations.len(), 5);
}

#[test]
fn a_write_cut_short_leaves_the_factory_keys() {
    let (mut c, _s, st) = FakeNd75::new();
    let custom = patch_slot(
        &default_base_layer(),
        38,
        encode_binding(&KeyBinding::key(key::Z)),
    );
    // The same layer, but only three packets arrive.
    st.lock().unwrap().base = custom;
    c.send_feature(&command_packet_param(
        op::WRITE_KEYMAP_L0,
        KEYMAP_PACKET_COUNT as u8,
    ))
    .unwrap();
    for p in &custom[..3] {
        c.send_feature(p).unwrap();
    }
    {
        let s = st.lock().unwrap();
        assert!(s.in_data_phase());
        // The page was erased at the start: the old keys are gone.
        assert_eq!(s.base, default_base_layer());
        assert_eq!(s.writes, 0);
    }
    // An END or a new command inside the data phase is just more data.
    c.send_feature(&command_packet(op::END)).unwrap();
    assert!(st.lock().unwrap().in_data_phase());
    // After the timeout the keyboard takes commands again, still on defaults.
    st.lock().unwrap().abandon_write();
    assert_eq!(st.lock().unwrap().base, default_base_layer());
}

#[test]
fn writing_a_layer_twice_keeps_the_new_keys() {
    let (mut d, st) = device();
    let custom = patch_slot(
        &default_base_layer(),
        38,
        encode_binding(&KeyBinding::key(key::Z)),
    );
    d.write_keymap_raw(Layer::Base, &custom).unwrap();
    d.write_keymap_raw(Layer::Base, &custom).unwrap();
    assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), custom);
    assert_eq!(st.lock().unwrap().writes_base, 2);
}

#[test]
fn a_settings_write_cut_short_leaves_the_factory_page() {
    let (mut c, _s, st) = FakeNd75::new();
    let mut custom = st.lock().unwrap().settings;
    custom[2] = 1;
    st.lock().unwrap().settings = custom;
    c.send_feature(&command_packet_param(op::WRITE_SETTINGS, 1))
        .unwrap();
    let s = st.lock().unwrap();
    assert!(s.in_data_phase());
    assert_ne!(s.settings, custom);
}
