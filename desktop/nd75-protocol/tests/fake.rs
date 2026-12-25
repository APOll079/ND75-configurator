use nd75_protocol::commands::op;
use nd75_protocol::fake::FakeNd75;
use nd75_protocol::keycodes::key;
use nd75_protocol::keymap::*;
use nd75_protocol::tft::FRAME_BYTES;
use nd75_protocol::{KeyBinding, Layer, Nd75Device};

fn device() -> (
    Nd75Device,
    std::sync::Arc<std::sync::Mutex<nd75_protocol::fake::FakeState>>,
) {
    let (c, s, st) = FakeNd75::new();
    (Nd75Device::new(c, Some(s)), st)
}

#[test]
fn firmware_version_is_v12() {
    let (mut d, st) = device();
    assert_eq!(d.firmware_version().unwrap().version, "V12");
    assert_eq!(st.lock().unwrap().ops, vec![op::DEVICE_INFO, op::END]);
}

#[test]
fn base_layer_has_default_bindings_and_terminator() {
    let (mut d, _) = device();
    let layer = d.read_keymap_raw(Layer::Base).unwrap();
    assert!(raw_layer_problems(&layer).is_empty());
    // slot 1 = Esc, slot 38 = Q (page 2, number 6), slot 94 = Space
    assert_eq!(read_slot_bytes(&layer, 1), [0x02, 0, key::ESCAPE, 0]);
    assert_eq!(read_slot_bytes(&layer, 38), [0x02, 0, key::Q, 0]);
    assert_eq!(read_slot_bytes(&layer, 94), [0x02, 0, key::SPACE, 0]);
    assert_eq!(read_slot_bytes(&layer, 0), [0; 4]);
    let fnl = d.read_keymap_raw(Layer::Fn).unwrap();
    assert_eq!(read_slot_bytes(&fnl, 1), [0; 4]); // firmware default (Reset)
    assert_eq!(read_slot_bytes(&fnl, 2), [0x02, 0, key::F1, 0]);
}

#[test]
fn patch_one_slot_write_read_back_changes_only_that_slot() {
    let (mut d, st) = device();
    let before = d.read_keymap_raw(Layer::Base).unwrap();
    let new = encode_binding(&KeyBinding::key(key::Z));
    let patched = patch_slot(&before, 38, new);
    d.write_keymap_raw(Layer::Base, &patched).unwrap();
    let after = d.read_keymap_raw(Layer::Base).unwrap();
    assert_eq!(changed_slots(&before, &after), vec![38]);
    assert_eq!(read_slot_bytes(&after, 38), new);
    assert_eq!(after, patched);
    let s = st.lock().unwrap();
    assert_eq!((s.writes, s.writes_base, s.writes_fn), (1, 1, 0));
    assert!(s.ops.contains(&op::WRITE_KEYMAP_L0));
    assert!(!s.ops.contains(&op::WRITE_KEYMAP_L1));
}

#[test]
fn fn_layer_write_is_stored_separately() {
    let (mut d, st) = device();
    let fnl = d.read_keymap_raw(Layer::Fn).unwrap();
    let patched = patch_slot(&fnl, 2, [0x02, 0, key::F5, 0]);
    d.write_keymap_raw(Layer::Fn, &patched).unwrap();
    assert_eq!(d.read_keymap_raw(Layer::Fn).unwrap(), patched);
    let s = st.lock().unwrap();
    assert_eq!(s.base, nd75_protocol::fake::default_base_layer());
    assert_eq!(s.writes_fn, 1);
}

#[test]
fn rgb_and_config_writes_are_acked_and_recorded() {
    use nd75_protocol::config::*;
    let (mut d, st) = device();
    d.set_rgb_state(&nd75_protocol::rgb::DEFAULT_RGB_STATE)
        .unwrap();
    d.write_config(&win_lock_payload(true)).unwrap();
    let s = st.lock().unwrap();
    assert_eq!(s.last_rgb.unwrap()[0], 1);
    assert_eq!(s.configs.len(), 1);
    assert_eq!(s.configs[0][3], 0x30);
    assert_eq!(
        s.ops,
        vec![
            op::BEGIN_TX,
            op::WRITE_RGB_STATE,
            op::END,
            op::BEGIN_TX,
            op::READ_RGB_STATE,
            op::END,
            op::BEGIN_TX,
            op::WRITE_CONFIG,
            op::END
        ]
    );
}

#[test]
fn upload_image_of_one_frame_completes() {
    let (mut d, st) = device();
    let pixels = vec![0xabu8; FRAME_BYTES];
    let mut last = (0, 0);
    d.upload_image(&pixels, &[0], &mut |a, b| last = (a, b))
        .unwrap();
    assert_eq!(last, (16, 16));
    let s = st.lock().unwrap();
    assert_eq!(s.uploads, 1);
    assert_eq!(s.screen_chunks.len(), 16);
    assert_eq!(s.ops, vec![op::BEGIN_TX, op::TFT_BEGIN, op::END]);
}

#[test]
fn upload_image_of_141_frames_completes() {
    use nd75_protocol::tft::MAX_FRAMES;
    let (mut d, st) = device();
    let pixels = vec![0x5au8; FRAME_BYTES * MAX_FRAMES];
    let delays = vec![30u8; MAX_FRAMES];
    let mut last = (0, 0);
    d.upload_image(&pixels, &delays, &mut |a, b| last = (a, b))
        .unwrap();
    let want = (FRAME_BYTES * MAX_FRAMES + 256).div_ceil(4096);
    assert_eq!(want, 2231);
    assert_eq!(last, (want, want));
    let s = st.lock().unwrap();
    assert_eq!(s.uploads, 1);
    assert_eq!(s.screen_chunks.len(), want);
    assert_eq!(s.screen_chunks[0][0], 141);
    assert_eq!(s.screen_chunks[0][141], 30);
    assert!(s.violations.is_empty());
}

#[test]
fn read_macros_returns_what_was_written() {
    use nd75_protocol::macros::{decode_macros, encode_macros, MacroStep, StepKind};
    let (mut d, st) = device();
    let empty = d.read_macros().unwrap();
    assert_eq!(empty.len(), 48);
    assert!(decode_macros(&empty).unwrap().is_empty());
    let m = vec![vec![
        MacroStep {
            usage: 4,
            down: true,
            delay: 5,
            kind: StepKind::Key,
        },
        MacroStep {
            usage: 4,
            down: false,
            delay: 300,
            kind: StepKind::Key,
        },
    ]];
    d.write_macros(&encode_macros(&m).unwrap()).unwrap();
    let back = d.read_macros().unwrap();
    assert_eq!(back.len(), 48);
    assert_eq!(decode_macros(&back).unwrap(), m);
    let ops = st.lock().unwrap().ops.clone();
    assert!(ops.contains(&0x14));
    assert!(!ops.contains(&0x20) && !ops.contains(&0x38));
}

#[test]
fn read_rgb_state_returns_default_then_last_write() {
    use nd75_protocol::rgb::{RgbState, DEFAULT_RGB_STATE};
    let (mut d, st) = device();
    assert_eq!(d.read_rgb_state().unwrap(), DEFAULT_RGB_STATE);
    let s = RgbState {
        mode: 6,
        brightness: 2,
        ..DEFAULT_RGB_STATE
    };
    d.set_rgb_state(&s).unwrap();
    assert_eq!(d.read_rgb_state().unwrap(), s);
    assert_eq!(
        st.lock().unwrap().ops,
        vec![
            op::BEGIN_TX,
            op::READ_RGB_STATE,
            op::END,
            op::BEGIN_TX,
            op::WRITE_RGB_STATE,
            op::END,
            // Read back by the write, then asked for.
            op::BEGIN_TX,
            op::READ_RGB_STATE,
            op::END,
            op::BEGIN_TX,
            op::READ_RGB_STATE,
            op::END
        ]
    );
}
