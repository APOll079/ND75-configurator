use nd75_protocol::commands::*;
use nd75_protocol::packet::*;

#[test]
fn builds_64_byte_zero_filled_packets() {
    let p = empty_packet();
    assert_eq!(p.len(), PACKET_SIZE);
    assert!(p.iter().all(|&b| b == 0));
}

#[test]
fn begin_tx_packet_matches_bundle() {
    let p = begin_tx_packet();
    assert_eq!(p[0], CATEGORY);
    assert_eq!(p[1], 0x18);
    assert_eq!(p[1], op::BEGIN_TX);
    assert!(p[2..].iter().all(|&b| b == 0));
}

#[test]
fn begin_tx_rgb_packet_alternate_handshake() {
    let p = begin_tx_rgb_packet();
    assert_eq!(p[0], CATEGORY);
    assert_eq!(p[1], 0x19);
    assert_eq!(p[1], op::BEGIN_TX_RGB);
}

#[test]
fn end_packet_matches_bundle() {
    let p = end_packet();
    assert_eq!(p[0], CATEGORY);
    assert_eq!(p[1], op::END);
    assert_eq!(p[1], 0x02);
    assert_eq!(p[8], 0);
    assert_eq!(end_packet_param(1)[8], 1);
}

fn check(opcode: u8, wire: u8, param: u8) {
    let p = command_packet_param(opcode, param);
    assert_eq!(p[0], 0x04);
    assert_eq!(p[1], wire);
    assert_eq!(p[8], param);
}

#[test]
fn command_packets_match_bundle() {
    check(op::READ_KEYMAP_L0, 0x10, 9);
    check(op::READ_KEYMAP_L1, 0x26, 9);
    check(op::WRITE_KEYMAP_L0, 0x11, 9);
    check(op::WRITE_KEYMAP_L1, 0x27, 9);
    check(op::DEVICE_INFO, 0x05, 2);
    check(op::READ_RGB_STATE, 0x12, 2);
    check(op::WRITE_RGB_STATE, 0x13, 1);
    check(op::WRITE_CONFIG, 0x28, 1);
    let p = command_packet_param(op::READ_KEYMAP_L0, 9);
    assert_eq!(p[2], 0);
    assert_eq!(p[9], 0);
}

#[test]
fn tft_begin_little_endian_length() {
    // TS test builds it by hand with length 64800 = 0xFD20.
    let mut p = command_packet(op::TFT_BEGIN);
    p[2] = 0x02;
    p[8] = (64800u32 & 0xff) as u8;
    p[9] = ((64800u32 >> 8) & 0xff) as u8;
    assert_eq!(
        (p[0], p[1], p[2], p[8], p[9]),
        (0x04, 0x72, 0x02, 0x20, 0xfd)
    );
    assert_eq!(nd75_protocol::tft::tft_begin_packet(64800)[9], 0xfd);
}

#[test]
fn raw_byte_overrides() {
    let mut p = command_packet_param(op::WRITE_CONFIG, 1);
    p[3] = 0x42;
    p[4] = 0x07;
    p[5] = 0x18;
    assert_eq!(&p[3..6], &[0x42, 0x07, 0x18]);
}

#[test]
fn terminator_at_62_63() {
    let mut p = empty_packet();
    apply_terminator(&mut p);
    assert_eq!((p[62], p[63]), (TERMINATOR_HI, TERMINATOR_LO));
    assert_eq!((p[62], p[63]), (0xaa, 0x55));
}

#[test]
fn is_ack_cases() {
    let mut ack = [0u8; 64];
    ack[3] = 1;
    assert!(is_ack(&ack));
    ack[3] = 0;
    assert!(!is_ack(&ack));
    ack[3] = 0xff;
    assert!(!is_ack(&ack));
    assert!(!is_ack(&[0u8; 2]));
}

#[test]
fn to_hex_formats() {
    assert_eq!(to_hex(&[0x04, 0x18, 0x00, 0xaa, 0x55]), "04 18 00 aa 55");
    assert_eq!(to_hex(&[0x00, 0x0f, 0xa0]), "00 0f a0");
}

#[test]
fn usb_ids_and_layer_opcodes() {
    use nd75_protocol::Layer;
    assert_eq!((VENDOR_ID, PRODUCT_ID), (0x36b5, 0x2ba7));
    assert_eq!((CONTROL_USAGE_PAGE, CONTROL_USAGE), (0xff13, 0x01));
    assert_eq!((SCREEN_USAGE_PAGE, SCREEN_USAGE), (0xff68, 0x61));
    assert_eq!(read_keymap_op(Layer::Base), 0x10);
    assert_eq!(read_keymap_op(Layer::Fn), 0x26);
    assert_eq!(write_keymap_op(Layer::Base), 0x11);
    assert_eq!(write_keymap_op(Layer::Fn), 0x27);
    assert_eq!(MAX_KEY_SLOTS, 144);
}
