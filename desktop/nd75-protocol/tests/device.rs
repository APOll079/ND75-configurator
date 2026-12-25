use nd75_protocol::commands::*;
use nd75_protocol::keycodes::key;
use nd75_protocol::keymap::*;
use nd75_protocol::rgb::*;
use nd75_protocol::transport::SharedMock;
use nd75_protocol::{Error, KeyBinding, Layer, Nd75Device};

fn ack() -> [u8; 64] {
    let mut a = [0u8; 64];
    a[3] = 1;
    a
}

fn setup() -> (SharedMock, SharedMock, Nd75Device) {
    let c = SharedMock::new();
    let s = SharedMock::new();
    let d = Nd75Device::new(Box::new(c.clone()), Some(Box::new(s.clone())));
    (c, s, d)
}

/// The keyboard's answer to a read command: the command with `[3]=1`.
fn echo(opcode: u8) -> [u8; 64] {
    let mut a = ack();
    a[0] = CATEGORY;
    a[1] = opcode;
    a
}

/// A write that goes through (begin, command, END) and the read that finds
/// `pages` on the keyboard afterwards.
fn queue_write(c: &SharedMock, read: u8, pages: &[[u8; 64]]) {
    let mut m = c.lock();
    for _ in 0..4 {
        m.queue_response(ack());
    }
    m.queue_response(echo(read));
    for p in pages {
        m.queue_response(*p);
    }
    m.queue_response(ack());
}

#[test]
fn firmware_version_sends_device_info_and_parses_version() {
    let (c, _s, mut d) = setup();
    let mut payload = [0u8; 64];
    payload[4..8].copy_from_slice(&[0xb5, 0x36, 0xa7, 0x2b]);
    payload[8] = 5;
    payload[9] = 1;
    {
        let mut m = c.lock();
        m.queue_response(ack());
        m.queue_response(payload);
        m.queue_response([0; 64]);
        m.queue_response(ack());
    }
    let info = d.firmware_version().unwrap();
    assert_eq!(info.version, "V15");
    let m = c.lock();
    assert_eq!(
        (m.sent[0][0], m.sent[0][1], m.sent[0][8]),
        (CATEGORY, op::DEVICE_INFO, 2)
    );
}

#[test]
fn write_keymap_sends_full_handshake_payloads_and_end_for_base() {
    let (c, _s, mut d) = setup();
    let mut map = blank_keymap();
    map[0] = KeyBinding::key(key::A);
    queue_write(&c, op::READ_KEYMAP_L0, &encode_keymap(&map));
    d.write_keymap_raw(Layer::Base, &encode_keymap(&map))
        .unwrap();
    let m = c.lock();
    // Then it is read back: begin, command, END.
    assert_eq!(m.sent.len(), 1 + 1 + KEYMAP_PACKET_COUNT + 1 + 3);
    assert_eq!(m.sent[0][1], op::BEGIN_TX);
    assert_eq!(m.sent[1][1], op::WRITE_KEYMAP_L0);
    assert_eq!(m.sent[1][8], KEYMAP_PACKET_COUNT as u8);
    assert_eq!(m.sent[2][0], 0x02);
    assert_eq!(m.sent[2][2], key::A);
    let end = m.sent[2 + KEYMAP_PACKET_COUNT];
    assert_eq!(end[1], op::END);
    assert_eq!(end[8], 1);
}

#[test]
fn write_keymap_uses_l1_for_fn_layer() {
    let (c, _s, mut d) = setup();
    let blank = encode_keymap(&blank_keymap());
    queue_write(&c, op::READ_KEYMAP_L1, &blank);
    d.write_keymap_raw(Layer::Fn, &blank).unwrap();
    let m = c.lock();
    assert_eq!(m.sent[1][1], op::WRITE_KEYMAP_L1);
    assert_eq!(m.sent[1][1], 0x27);
}

#[test]
fn write_keymap_errors_if_command_not_acknowledged() {
    let (c, _s, mut d) = setup();
    {
        let mut m = c.lock();
        m.queue_response(ack());
        let mut refused = echo(op::WRITE_KEYMAP_L0);
        refused[3] = 0xff;
        m.queue_response(refused);
    }
    let err = d
        .write_keymap_raw(Layer::Base, &encode_keymap(&blank_keymap()))
        .unwrap_err();
    assert!(matches!(err, Error::NoAck(_)));
}

fn queue_read(c: &SharedMock, opcode: u8) {
    let mut m = c.lock();
    m.queue_response(ack());
    m.queue_response(echo(opcode));
    for _ in 0..9 {
        m.queue_response([0; 64]);
    }
    m.queue_response(ack());
}

#[test]
fn read_keymap_issues_l0_for_base() {
    let (c, _s, mut d) = setup();
    queue_read(&c, op::READ_KEYMAP_L0);
    d.read_keymap_raw(Layer::Base).unwrap();
    let m = c.lock();
    assert_eq!(m.sent[1][1], op::READ_KEYMAP_L0);
    assert_eq!(m.sent[1][1], 0x10);
}

#[test]
fn read_keymap_issues_l1_for_fn() {
    let (c, _s, mut d) = setup();
    queue_read(&c, op::READ_KEYMAP_L1);
    d.read_keymap_raw(Layer::Fn).unwrap();
    assert_eq!(c.lock().sent[1][1], op::READ_KEYMAP_L1);
}

#[test]
fn set_rgb_state_sends_begin_op_payload_end() {
    let (c, _s, mut d) = setup();
    let state = RgbState {
        mode: 9,
        color: Color {
            r: 255,
            g: 128,
            b: 0,
        },
        rainbow: true,
        brightness: 4,
        speed: 2,
        ..DEFAULT_RGB_STATE
    };
    queue_write(&c, op::READ_RGB_STATE, &[encode_rgb_state(&state)]);
    d.set_rgb_state(&state).unwrap();
    let m = c.lock();
    assert_eq!(m.sent[0][1], op::BEGIN_TX);
    assert_eq!(m.sent[1][1], op::WRITE_RGB_STATE);
    let p = m.sent[2];
    assert_eq!(&p[..4], &[10, 255, 128, 0]);
    assert_eq!((p[8], p[9], p[10]), (1, 4, 2));
    assert_eq!((p[14], p[15]), (0xaa, 0x55));
    assert_eq!(m.sent[3][1], op::END);
}

#[test]
fn upload_image_sends_tft_begin_and_pumps_chunks_per_input_report() {
    let (c, s, mut d) = setup();
    let pixels: Vec<u8> = (0..200).map(|i| (i % 256) as u8).collect();
    s.lock().queue_answer(vec![0; 64]);
    let mut seen = Vec::new();
    d.upload_image(&pixels, &[0], &mut |a, b| seen.push((a, b)))
        .unwrap();
    assert_eq!(seen, vec![(1, 1)]);
    let m = c.lock();
    let tft = m.sent[1];
    assert_eq!(
        (tft[1], tft[2], tft[8], tft[9]),
        (op::TFT_BEGIN, 0x02, 1, 0)
    );
    assert_eq!(m.sent.last().unwrap()[1], op::END);
    let sm = s.lock();
    assert_eq!(sm.sent_output.len(), 1);
    assert_eq!(sm.sent_output[0].len(), 4096);
}

#[test]
fn upload_image_stall_mentions_chunk_index() {
    let (_c, _s, mut d) = setup();
    let err = d
        .upload_image(&[0u8; 100], &[0], &mut |_, _| {})
        .unwrap_err();
    assert!(err.to_string().contains("chunk 0"), "{err}");
}

#[test]
fn upload_image_errors_without_screen() {
    let mut d = Nd75Device::new(Box::new(SharedMock::new()), None);
    let err = d
        .upload_image(&[0u8; 100], &[0], &mut |_, _| {})
        .unwrap_err();
    assert!(matches!(err, Error::NoScreen));
}

#[test]
fn write_config_applies_terminator_and_sends_payload() {
    let (c, _s, mut d) = setup();
    d.write_config(&[0u8; 64]).unwrap();
    let m = c.lock();
    assert_eq!(m.sent[1][1], op::WRITE_CONFIG);
    assert_eq!((m.sent[2][62], m.sent[2][63]), (0xaa, 0x55));
}

#[test]
fn a_reply_left_from_an_earlier_upload_does_not_count() {
    let (_c, s, mut d) = setup();
    // Came in after the last upload had given up.
    s.lock().queue_input(vec![0; 64]);
    let err = d
        .upload_image(&[0u8; 100], &[0], &mut |_, _| {})
        .unwrap_err();
    assert!(err.to_string().contains("chunk 0"), "{err}");
}

/// The version decides where the ISO keys are, so a page that isn't the
/// device info is not believed.
#[test]
fn a_reply_that_is_not_the_device_info_is_refused() {
    let (c, _s, mut d) = setup();
    for _ in 0..2 {
        let mut m = c.lock();
        m.queue_response(ack());
        m.queue_response([0x55; 64]);
        m.queue_response([0; 64]);
        m.queue_response(ack());
    }
    let err = d.firmware_version().unwrap_err();
    assert!(err.to_string().contains("looks wrong"), "{err}");
}
