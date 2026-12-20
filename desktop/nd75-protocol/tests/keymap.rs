use nd75_protocol::commands::*;
use nd75_protocol::keycodes::{consumer, key, modifier};
use nd75_protocol::keymap::*;
use nd75_protocol::{KeyBinding, KeyPage, Packet};

fn with(first: &[KeyBinding]) -> Vec<KeyBinding> {
    let mut m = blank_keymap();
    m[..first.len()].copy_from_slice(first);
    m
}

#[test]
fn produces_9_packets_of_64_bytes() {
    let packets = encode_keymap(&blank_keymap());
    assert_eq!(packets.len(), KEYMAP_PACKET_COUNT);
    assert!(packets.iter().all(|p| p.len() == PACKET_SIZE));
}

#[test]
fn terminator_on_last_packet_only() {
    let packets = encode_keymap(&blank_keymap());
    assert_eq!(
        (packets[8][62], packets[8][63]),
        (TERMINATOR_HI, TERMINATOR_LO)
    );
    for p in &packets[..8] {
        assert_eq!((p[62], p[63]), (0, 0));
    }
}

#[test]
fn encodes_plain_keyboard_binding() {
    let p = encode_keymap(&with(&[KeyBinding::key(key::A)]));
    assert_eq!(&p[0][..4], &[0x02, 0, key::A, 0]);
}

#[test]
fn encodes_keyboard_binding_with_modifiers() {
    let b = KeyBinding::key_with(key::C, modifier::CTRL_L | modifier::SHIFT_L);
    let p = encode_keymap(&with(&[b]));
    assert_eq!(&p[0][..3], &[0x02, 0x03, key::C]);
}

#[test]
fn encodes_consumer_volume_up() {
    let p = encode_keymap(&with(&[KeyBinding::consumer(consumer::VOLUME_UP)]));
    assert_eq!(&p[0][..3], &[0x03, 0xe9, 0x00]);
}

#[test]
fn encodes_multi_byte_consumer_calculator() {
    let p = encode_keymap(&with(&[KeyBinding::consumer(consumer::CALCULATOR)]));
    assert_eq!(&p[0][..3], &[0x03, 0x92, 0x01]);
}

#[test]
fn encodes_mouse_button() {
    let p = encode_keymap(&with(&[KeyBinding::mouse(0x04)]));
    assert_eq!(&p[0][..3], &[0x01, 0x01, 0x04]);
}

#[test]
fn encodes_system_binding_in_consumer_slot() {
    let p = encode_keymap(&with(&[KeyBinding::system(0x0001)]));
    assert_eq!(&p[0][..4], &[0x03, 0x01, 0x00, 0x00]);
}

#[test]
fn packs_16_keys_into_first_packet() {
    let keys: Vec<KeyBinding> = (0..16).map(|i| KeyBinding::key(key::A + i)).collect();
    let p = encode_keymap(&with(&keys));
    assert_eq!(p[0][2], key::A);
    assert_eq!(p[0][6], key::B);
    assert_eq!(p[0][10], key::C);
    assert_eq!(p[0][62], key::P);
}

#[test]
fn overflows_into_second_packet_at_slot_16() {
    let mut m = blank_keymap();
    m[16] = KeyBinding::key(key::Q);
    assert_eq!(encode_keymap(&m)[1][2], key::Q);
}

#[test]
#[should_panic(expected = "at most")]
fn rejects_keymaps_larger_than_max_key_slots() {
    encode_keymap(&vec![KeyBinding::unbound(); 200]);
}

#[test]
fn round_trips_through_encode_decode() {
    let original = with(&[
        KeyBinding::key(key::A),
        KeyBinding::key_with(key::B, modifier::CTRL_L),
        KeyBinding::consumer(consumer::VOLUME_UP),
        KeyBinding::mouse(0x04),
    ]);
    let d = decode_keymap(&encode_keymap(&original));
    assert_eq!((d[0].page, d[0].usage_low), (KeyPage::Keyboard, key::A));
    assert_eq!(
        (d[1].page, d[1].usage_low, d[1].modifiers),
        (KeyPage::Keyboard, key::B, modifier::CTRL_L)
    );
    assert_eq!((d[2].page, d[2].usage_low), (KeyPage::Consumer, 0xe9));
    assert_eq!((d[3].page, d[3].usage_low), (KeyPage::Mouse, 0x04));
}

#[test]
fn blank_keymap_is_144_unbound() {
    let m = blank_keymap();
    assert_eq!(m.len(), 144);
    assert!(m
        .iter()
        .all(|b| b.usage_low == 0 && b.page == KeyPage::Keyboard));
}

// ---- raw-keymap.test.ts ----

fn layer() -> Layer9 {
    let mut p: Layer9 = [[0; 64]; 9];
    p[8][62] = 0xaa;
    p[8][63] = 0x55;
    p
}

#[test]
fn encodes_bindings_the_way_the_official_export_stores_them() {
    assert_eq!(
        encode_binding(&KeyBinding::key_with(0, modifier::ALT_R)),
        [0x02, 0x40, 0x00, 0x00]
    );
    assert_eq!(
        encode_binding(&KeyBinding::key(0x33)),
        [0x02, 0x00, 0x33, 0x00]
    );
    assert_eq!(
        encode_binding(&KeyBinding::key_with(0x06, modifier::CTRL_L)),
        [0x02, 0x01, 0x06, 0x00]
    );
    assert_eq!(
        encode_binding(&KeyBinding::consumer(consumer::VOLUME_UP)),
        [0x03, 0xe9, 0x00, 0x00]
    );
    assert_eq!(
        decode_binding([0x02, 0x40, 0, 0]),
        KeyBinding::key_with(0, modifier::ALT_R)
    );
}

#[test]
fn changes_exactly_one_slot_and_keeps_unknown_bytes() {
    let mut before = layer();
    before[2][8..12].copy_from_slice(&[0x09, 0x07, 0x05, 0x01]); // slot 34
    before[6][44..48].copy_from_slice(&[0x02, 0x00, 0x32, 0x00]); // slot 107
    let after = patch_slot(&before, 107, [0x02, 0x00, 0x33, 0x00]);
    assert_eq!(changed_slots(&before, &after), vec![107]);
    assert_eq!(read_slot_bytes(&after, 107), [0x02, 0x00, 0x33, 0x00]);
    assert_eq!(read_slot_bytes(&after, 34), [0x09, 0x07, 0x05, 0x01]);
    assert_eq!(after[8][62], 0xaa);
    assert_eq!(read_slot_bytes(&before, 107), [0x02, 0x00, 0x32, 0x00]);
}

#[test]
#[should_panic(expected = "terminator")]
fn refuses_the_terminator_slot() {
    patch_slot(&layer(), 143, [0, 0, 0, 0]);
}

#[test]
#[should_panic(expected = "outside")]
fn refuses_out_of_range_slots() {
    patch_slot(&layer(), 144, [0, 0, 0, 0]);
}

#[test]
fn flags_layers_unsafe_to_write_back() {
    assert!(raw_layer_problems(&layer()).is_empty());
    let mut no_term = layer();
    no_term[8][63] = 0;
    assert_eq!(
        raw_layer_problems(&no_term),
        vec!["the last packet has no 0xAA 0x55 terminator".to_string()]
    );
    let short: Vec<Packet> = layer()[..8].to_vec();
    assert!(raw_layer_problems(&short)[0].starts_with("expected 9 packets"));
}

#[test]
fn scroll_and_macro_bindings_round_trip() {
    use nd75_protocol::keycodes::MOUSE_WHEEL;
    use nd75_protocol::keymap::{decode_binding, encode_binding};
    // Bytes as the official configurator writes them.
    for bytes in [
        [1, 3, 0xff, 0],
        [1, 3, 1, 0],
        [1, 1, 0x10, 0],
        [6, 0, 0, 0],
        [6, 2, 1, 5],
    ] {
        assert_eq!(encode_binding(&decode_binding(bytes)), bytes);
    }
    let up = decode_binding([1, 3, 0xff, 0]);
    assert_eq!((up.page, up.usage_high), (KeyPage::Mouse, MOUSE_WHEEL));
    assert_eq!(decode_binding([6, 0, 0, 0]).page, KeyPage::Macro);
}

#[test]
fn tap_sequence_kind_7_round_trips() {
    // Experimental, FIRMWARE_MAP_2 section 8.1: wire [7, u1, u2, u3].
    for bytes in [
        [7, key::A, key::B, key::C],
        [7, key::A, 0, 0],
        [7, 0, key::B, 0],
        [7, 0, 0, key::C],
        [7, 0xff, 0x80, 0x01],
    ] {
        let b = decode_binding(bytes);
        assert_eq!(b.page, KeyPage::TapSequence);
        assert_eq!(encode_binding(&b), bytes);
    }
    let b = decode_binding([7, 4, 5, 6]);
    assert_eq!((b.usage_low, b.usage_high, b.modifiers), (4, 5, 6));
}

#[test]
fn tap_sequence_survives_a_full_keymap_round_trip() {
    let tap = KeyBinding {
        page: KeyPage::TapSequence,
        usage_low: key::A,
        usage_high: key::B,
        modifiers: key::C,
    };
    let packets = encode_keymap(&with(&[KeyBinding::key(key::A), tap]));
    assert_eq!(read_slot_bytes(&packets, 1), [7, key::A, key::B, key::C]);
    assert_eq!(decode_keymap(&packets)[1], tap);
}
