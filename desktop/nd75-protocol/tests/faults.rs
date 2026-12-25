//! Writes that fail halfway. The keyboard then takes whatever it is sent as
//! page data until it gives up, about 2 s later.
use nd75_protocol::commands::op;
use nd75_protocol::fake::{default_base_layer, FakeNd75, FakeState, Fault};
use nd75_protocol::keymap::patch_slot;
use nd75_protocol::{Layer, Nd75Device};
use std::sync::{Arc, Mutex};

fn device(faults: &[Fault]) -> (Nd75Device, Arc<Mutex<FakeState>>) {
    let (c, s, st) = FakeNd75::with_live();
    st.lock().unwrap().faults.extend(faults);
    (Nd75Device::new(c, Some(s)), st)
}

#[test]
fn a_write_that_fails_halfway_is_written_again() {
    let (mut d, st) = device(&[Fault::Data(3)]);
    let target = patch_slot(&default_base_layer(), 65, [2, 0, 0x68, 0]);
    d.write_keymap_raw(Layer::Base, &target).unwrap();
    let s = st.lock().unwrap();
    assert_eq!(s.base, target);
    assert!(s.violations.is_empty(), "{:?}", s.violations);
}

/// The second try doesn't get as far as the ACK. The page is still erased.
fn second_try_fails(second: Fault) {
    let (mut d, st) = device(&[Fault::Data(3), second]);
    let target = patch_slot(&default_base_layer(), 65, [2, 0, 0x68, 0]);
    d.write_keymap_raw(Layer::Base, &target).unwrap();
    let s = st.lock().unwrap();
    assert_eq!(s.base, target);
    assert!(s.violations.is_empty(), "{:?}", s.violations);
}

#[test]
fn a_half_written_page_is_tried_again_after_a_lost_begin() {
    second_try_fails(Fault::Command(op::BEGIN_TX));
}

#[test]
fn a_half_written_page_is_tried_again_after_a_lost_write_command() {
    second_try_fails(Fault::Command(op::WRITE_KEYMAP_L0));
}

#[test]
fn a_half_written_page_is_tried_again_after_a_refusal() {
    second_try_fails(Fault::Refuse(op::WRITE_KEYMAP_L0));
}

#[test]
fn a_write_that_never_started_is_not_repeated() {
    let (mut d, st) = device(&[Fault::Refuse(op::WRITE_KEYMAP_L0)]);
    let e = d.write_keymap_raw(Layer::Base, &default_base_layer());
    assert!(e.is_err());
    let s = st.lock().unwrap();
    let writes = s.ops.iter().filter(|o| **o == op::WRITE_KEYMAP_L0);
    assert_eq!(writes.count(), 1);
}

#[test]
fn no_battery_check_while_a_failed_write_is_pending() {
    // Every try loses its first packet.
    let (mut d, st) = device(&[Fault::Data(0); 3]);
    assert!(d.write_macros(&[[0; 64]; 2]).is_err());
    assert!(d.recovering());
    assert_eq!(d.battery_level().unwrap(), None);
    {
        let s = st.lock().unwrap();
        assert!(s.in_data_phase());
        assert!(!s.ops.contains(&op::READ_BATTERY));
        assert!(s.violations.is_empty(), "{:?}", s.violations);
    }
    // The next write waits it out, and then the battery answers again.
    d.write_macros(&[[0; 64]; 2]).unwrap();
    assert_eq!(d.battery_level().unwrap(), Some(4));
    let s = st.lock().unwrap();
    assert!(s.violations.is_empty(), "{:?}", s.violations);
}

#[test]
fn every_write_waits_for_live_lighting() {
    use nd75_protocol::rgb::DEFAULT_RGB_STATE;
    let (mut d, st) = device(&[]);
    let page = d.read_settings_page().unwrap();
    d.live_frame(&[(1, [255, 0, 0])]).unwrap();
    let sent = st.lock().unwrap().ops.len();
    for r in [
        d.write_macros(&[[0; 64]; 2]),
        d.write_keymap_raw(Layer::Base, &default_base_layer())
            .map(|_| ()),
        d.set_rgb_state(&DEFAULT_RGB_STATE),
        d.write_config(&[0; 64]),
        d.write_settings_page(&page),
        d.set_perkey(&[]).map(|_| ()),
    ] {
        assert!(r.unwrap_err().to_string().contains("live lighting"));
    }
    let s = st.lock().unwrap();
    assert_eq!(s.ops.len(), sent, "nothing was sent");
    assert!(s.violations.is_empty(), "{:?}", s.violations);
}

#[test]
fn a_settings_page_left_half_erased_is_repaired_by_the_next_change() {
    let (mut d, st) = device(&[]);
    st.lock().unwrap().settings[..5].fill(0xff);
    assert_eq!(d.set_debounce(4).unwrap(), 4);
    let mut want = nd75_protocol::settings_page::factory_settings_page();
    want[8] = 4;
    assert_eq!(st.lock().unwrap().settings, want);
}
