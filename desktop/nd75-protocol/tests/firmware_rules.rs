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
fn a_write_cut_short_leaves_the_page_erased() {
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
        // The page was erased at the start: what hasn't arrived is 0xFF.
        assert_eq!(s.base[..3], custom[..3]);
        assert_eq!(s.base[3..], [[0xFF; 64]; 6]);
        assert_eq!(s.writes, 0);
    }
    // An END or a new command inside the data phase is just more data.
    c.send_feature(&command_packet(op::END)).unwrap();
    assert!(st.lock().unwrap().in_data_phase());
    // After the timeout the keyboard takes commands again; the page is damaged.
    st.lock().unwrap().abandon_write();
    let left = st.lock().unwrap().base;
    assert!(!raw_layer_problems(&left).is_empty());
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

#[test]
fn v103_keeps_the_iso_keys_in_the_old_numbering_for_the_app() {
    // Firmware V1.03 holds `<` and `#` in slots 111 and 110; the device
    // layer presents them as 108 and 107, like V1.01, and writes them back.
    let (c, s, st) = FakeNd75::with_version(13);
    let mut d = Nd75Device::new(c, Some(s));
    d.firmware_version().unwrap();
    let mut layer = d.read_keymap_raw(Layer::Base).unwrap();
    assert_eq!(read_slot_bytes(&layer, 108), [0x02, 0, 0x64, 0]);
    assert_eq!(read_slot_bytes(&layer, 107), [0x02, 0, 0x32, 0]);
    assert_eq!(
        read_slot_bytes(&st.lock().unwrap().base, 111),
        [0x02, 0, 0x64, 0]
    );
    let new = encode_binding(&KeyBinding::key(key::Z));
    layer = patch_slot(&layer, 108, new);
    d.write_keymap_raw(Layer::Base, &layer).unwrap();
    let s = st.lock().unwrap();
    assert_eq!(read_slot_bytes(&s.base, 111), new);
    assert_eq!(read_slot_bytes(&s.base, 108), [0; 4]);
    drop(s);
    assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), layer);
}

#[test]
fn v101_numbering_is_untouched() {
    let (mut d, st) = device();
    d.firmware_version().unwrap();
    let layer = d.read_keymap_raw(Layer::Base).unwrap();
    assert_eq!(layer, st.lock().unwrap().base);
}

#[test]
fn v103_fn_layer_and_both_iso_keys_round_trip() {
    let (c, s, st) = FakeNd75::with_version(13);
    let mut d = Nd75Device::new(c, Some(s));
    d.firmware_version().unwrap();
    for layer in [Layer::Base, Layer::Fn] {
        let mut l = d.read_keymap_raw(layer).unwrap();
        let before = l;
        for (slot, code) in [(107usize, 0x14u8), (108, 0x15)] {
            l = patch_slot(&l, slot, encode_binding(&KeyBinding::key(code)));
        }
        d.write_keymap_raw(layer, &l).unwrap();
        assert_eq!(d.read_keymap_raw(layer).unwrap(), l);
        let raw = if layer == Layer::Base {
            st.lock().unwrap().base
        } else {
            st.lock().unwrap().fn_layer
        };
        assert_eq!(changed_slots(&before, &l), vec![107, 108]);
        // On the board the new keys sit in V1.03's slots; 107 and 108 stay as they were.
        assert_eq!(
            read_slot_bytes(&raw, 110),
            encode_binding(&KeyBinding::key(0x14))
        );
        assert_eq!(
            read_slot_bytes(&raw, 111),
            encode_binding(&KeyBinding::key(0x15))
        );
        assert_eq!(read_slot_bytes(&raw, 107), [0; 4]);
        assert_eq!(read_slot_bytes(&raw, 108), [0; 4]);
    }
    assert!(st.lock().unwrap().violations.is_empty());
}

#[test]
fn v103_per_key_colour_for_the_iso_keys_uses_the_unchanged_led_slots() {
    use nd75_protocol::perkey::{decode_perkey, led_slot};
    let (c, s, _st) = FakeNd75::with_version(13);
    let mut d = Nd75Device::new(c, Some(s));
    d.firmware_version().unwrap();
    assert_eq!(led_slot(108), Some(111));
    assert_eq!(led_slot(107), Some(110));
    let page = d
        .set_perkey(&[(111, Some([1, 2, 3])), (110, Some([4, 5, 6]))])
        .unwrap();
    let m = decode_perkey(&page);
    assert_eq!(m[111], Some([1, 2, 3]));
    assert_eq!(m[110], Some([4, 5, 6]));
    // The keymap is untouched by a colour write.
    assert_eq!(
        read_slot_bytes(&d.read_keymap_raw(Layer::Base).unwrap(), 108),
        [0x02, 0, 0x64, 0]
    );
}

#[test]
fn versions_between_v101_and_v103_use_the_old_numbering() {
    for v in [10u8, 11, 12] {
        let (c, s, st) = FakeNd75::with_version(v);
        let mut d = Nd75Device::new(c, Some(s));
        d.firmware_version().unwrap();
        assert_eq!(
            d.read_keymap_raw(Layer::Base).unwrap(),
            default_base_layer()
        );
        drop(st);
    }
}

#[test]
fn an_erased_board_with_blank_layers_can_be_remapped() {
    for version in [12u8, 13] {
        let (c, s, st) = FakeNd75::with_version(version);
        let mut d = Nd75Device::new(c, Some(s));
        {
            let mut g = st.lock().unwrap();
            g.base = [[0; 64]; KEYMAP_PACKET_COUNT];
            g.fn_layer = [[0; 64]; KEYMAP_PACKET_COUNT];
        }
        d.firmware_version().unwrap();
        for layer in [Layer::Base, Layer::Fn] {
            let raw = d.read_keymap_raw(layer).unwrap();
            assert!(raw_layer_problems(&raw).is_empty());
            let patched = patch_slot(&raw, 1, [2, 0, 0x35, 0]);
            d.write_keymap_raw(layer, &patched).unwrap();
            let back = d.read_keymap_raw(layer).unwrap();
            assert_eq!(read_slot_bytes(&back, 1), [2, 0, 0x35, 0]);
            assert!(raw_layer_problems(&back).is_empty());
        }
        assert!(st.lock().unwrap().violations.is_empty());
    }
}
