use nd75_protocol::rgb::*;
use nd75_protocol::tft::*;

#[test]
fn mode_names() {
    assert_eq!(LIGHTING_MODE_NAMES[0], "Static");
    assert_eq!(LIGHTING_MODE_NAMES[19], "Off");
}

#[test]
fn off_is_static_black_brightness_zero() {
    let p = encode_rgb_state(&RgbState {
        mode: 19,
        ..DEFAULT_RGB_STATE
    });
    // Byte 0 = 0 would select the per-key map, so Off must not send it.
    assert_eq!(p[0], 1);
    assert_eq!(&p[1..14], &[0; 13]);
    assert_eq!((p[14], p[15]), (0xaa, 0x55));
}

#[test]
fn per_key_is_byte_zero_zero_with_brightness() {
    let p = encode_rgb_state(&RgbState {
        mode: MODE_PER_KEY,
        brightness: 3,
        ..DEFAULT_RGB_STATE
    });
    assert_eq!(p[0], 0);
    assert_eq!(&p[1..9], &[0; 8]);
    assert_eq!(p[9], 3);
    assert_eq!((p[14], p[15]), (0xaa, 0x55));
}

#[test]
fn levels_are_clamped() {
    let p = encode_rgb_state(&RgbState {
        brightness: 9,
        speed: 0,
        ..DEFAULT_RGB_STATE
    });
    assert_eq!((p[0], p[9], p[10]), (1, 5, 1));
}

#[test]
fn tft_constants_and_begin_packet() {
    assert_eq!(FRAME_BYTES, 64_800);
    let p = tft_begin_packet(0x1234);
    assert_eq!((p[0], p[1], p[2], p[8], p[9]), (4, 0x72, 2, 0x34, 0x12));
}

#[test]
fn chunking_header_and_padding() {
    let chunks = chunk_image(&[1, 2, 3], &[7, 9]);
    assert_eq!(chunks.len(), 1);
    assert_eq!(&chunks[0][..3], &[2, 9, 7]);
    assert_eq!(chunks[0][3], 0xff);
    assert_eq!(&chunks[0][256..259], &[1, 2, 3]);
    assert_eq!(chunks[0][259], 0xff);
}

#[test]
fn chunk_count_for_one_frame() {
    let pixels = vec![0x11u8; FRAME_BYTES];
    let chunks = chunk_image(&pixels, &[0]);
    assert_eq!(chunks.len(), (FRAME_BYTES + 256).div_ceil(4096));
    assert!(chunks.iter().all(|c| c.len() == 4096));
    assert_eq!(chunks[1][0], 0x11);
}

#[test]
fn rgba_to_rgb565_little_endian() {
    // red 0xF800 -> 00 f8; green 0x07E0 -> e0 07; blue 0x001F -> 1f 00
    assert_eq!(
        rgba_to_rgb565(&[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]),
        vec![0x00, 0xf8, 0xe0, 0x07, 0x1f, 0x00]
    );
}

#[test]
#[should_panic(expected = "multiple of 4")]
fn rgba_length_must_be_multiple_of_4() {
    rgba_to_rgb565(&[0; 3]);
}

#[test]
fn delays_are_ticks_of_two_ms_within_the_keyboards_range() {
    assert_eq!(TICK_MS, 2);
    assert_eq!(ticks_from_ms(0), MIN_TICKS);
    assert_eq!(ticks_from_ms(40), MIN_TICKS);
    assert_eq!(ticks_from_ms(100), 50);
    assert_eq!(ticks_from_ms(5000), 255);
}

#[test]
fn each_header_wait_belongs_to_the_next_frame() {
    let pixels = vec![0u8; FRAME_BYTES * 3];
    let c = chunk_image(&pixels, &[10, 20, 30]);
    assert_eq!(&c[0][..4], &[3, 20, 30, 10]);
}
