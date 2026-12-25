//! Every binding the key picker offers, on both layers, pressed on the real
//! firmware: what is sent has to be what the label says. Needs
//! `ND75_FIRMWARE`; run with `-- --include-ignored`.

use nd75_data::catalog::{build_catalog, with_modifiers, COMBO_MODIFIERS};
use nd75_data::fn_defaults::{fn_default, fn_media, is_fn_locked};
use nd75_data::layout::{layout, PhysicalKey, Variant, FN_SLOT};
use nd75_data::legends::LegendSet;
use nd75_emu::{find_firmware, Emu, Emulator};
use nd75_protocol::keymap::{encode_binding, patch_slot};
use nd75_protocol::perkey::led_slot;
use nd75_protocol::{KeyBinding, KeyPage, Layer, Nd75Device};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct Board {
    emu: Emulator,
    device: Nd75Device,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// (endpoint, report)
type Sent = Vec<(usize, Vec<u8>)>;

impl Board {
    fn new() -> Self {
        let path = std::env::var_os("ND75_FIRMWARE").expect("set ND75_FIRMWARE");
        let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
        let mut e = Emu::new(find_firmware(&file).expect("no V1.03 image"));
        e.run_ms(3000);
        let emu = Emulator::new(e);
        let (control, screen) = emu.open();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (emu, stop) = (emu.clone(), stop.clone());
            move || {
                while !stop.load(Ordering::Relaxed) {
                    emu.lock().run_ms(2);
                    std::thread::sleep(std::time::Duration::from_micros(100));
                }
            }
        });
        let mut device = Nd75Device::new(control, Some(screen));
        device.firmware_version().unwrap();
        Board {
            emu,
            device,
            stop,
            thread: Some(thread),
        }
    }

    fn write(&mut self, layer: Layer, keys: &[(usize, KeyBinding)]) {
        let mut map = self.device.read_keymap_raw(layer).unwrap();
        for (slot, b) in keys {
            map = patch_slot(&map, *slot, encode_binding(b));
        }
        self.device.write_keymap_raw(layer, &map).unwrap();
        self.emu.lock().run_ms(100);
    }

    /// Press the keys in order, let go in reverse; everything sent.
    fn tap(&self, keys: &[usize]) -> Sent {
        let mut e = self.emu.lock();
        e.host.reports.iter_mut().for_each(|r| r.clear());
        let slot = |s: &usize| led_slot(*s).unwrap_or(*s);
        for k in keys {
            e.key(slot(k), true);
            e.run_ms(40);
        }
        for k in keys.iter().rev() {
            e.key(slot(k), false);
            e.run_ms(40);
        }
        e.run_ms(40);
        assert_eq!(e.stopped(), None);
        e.host
            .reports
            .iter()
            .enumerate()
            .flat_map(|(i, r)| r.iter().map(move |r| (i, r.clone())))
            .collect()
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn boot(modifiers: u8, usage: u8) -> (usize, Vec<u8>) {
    (1, vec![modifiers, 0, usage, 0, 0, 0, 0, 0])
}

fn typed(modifiers: u8, usage: u8) -> Sent {
    vec![boot(modifiers, usage), boot(0, 0)]
}

fn consumer(usage: u16) -> Sent {
    let [lo, hi] = usage.to_le_bytes();
    vec![(2, vec![3, lo, hi]), (2, vec![3, 0, 0])]
}

fn mouse(buttons: u8, wheel: u8) -> Sent {
    vec![(2, vec![6, buttons, 0, 0, wheel]), (2, vec![6, 0, 0, 0, 0])]
}

/// What a label promises, from the USB usage tables and not from the key list.
fn promised(label: &str) -> Option<Sent> {
    let usage = |u: u8| Some(typed(0, u));
    let mods = [
        "Ctrl",
        "Shift",
        "Alt",
        "Win",
        "Right Ctrl",
        "Right Shift",
        "AltGr",
        "Right Win",
    ];
    if let Some(i) = mods.iter().position(|m| *m == label) {
        return Some(typed(1 << i, 0));
    }
    if label.len() == 1 && label.as_bytes()[0].is_ascii_uppercase() {
        return usage(4 + label.as_bytes()[0] - b'A');
    }
    if let Some(n) = label.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return usage(if n <= 12 { 0x39 + n } else { 0x68 + n - 13 });
    }
    if let Some(n) = label
        .strip_prefix("Num ")
        .and_then(|n| n.parse::<u8>().ok())
    {
        return usage(if n == 0 { 0x62 } else { 0x58 + n });
    }
    if let Ok(n) = label.parse::<u8>() {
        return usage(if n == 0 { 0x27 } else { 0x1d + n });
    }
    let keys: [(&str, u8); 29] = [
        ("Esc", 0x29),
        ("Tab", 0x2b),
        ("Caps Lock", 0x39),
        ("Space", 0x2c),
        ("Enter", 0x28),
        ("Backspace", 0x2a),
        ("Delete", 0x4c),
        ("Insert", 0x49),
        ("Menu", 0x65),
        ("Home", 0x4a),
        ("End", 0x4d),
        ("Page Up", 0x4b),
        ("Page Down", 0x4e),
        ("\u{2191}", 0x52),
        ("\u{2193}", 0x51),
        ("\u{2190}", 0x50),
        ("\u{2192}", 0x4f),
        ("Print Screen", 0x46),
        ("Scroll Lock", 0x47),
        ("Pause", 0x48),
        ("Num Lock", 0x53),
        ("Num /", 0x54),
        ("Num *", 0x55),
        ("Num \u{2212}", 0x56),
        ("Num +", 0x57),
        ("Num Enter", 0x58),
        ("Num .", 0x63),
        ("Num 0", 0x62),
        ("<", 0x64),
    ];
    if let Some((_, u)) = keys.iter().find(|(l, _)| *l == label) {
        return usage(*u);
    }
    let media: [(&str, u16); 23] = [
        ("Play/pause", 0xcd),
        ("Next track", 0xb5),
        ("Previous track", 0xb6),
        ("Fast forward", 0xb3),
        ("Rewind", 0xb4),
        ("Eject", 0xb8),
        ("Stop", 0xb7),
        ("Mute", 0xe2),
        ("Volume up", 0xe9),
        ("Volume down", 0xea),
        ("Brightness up", 0x6f),
        ("Brightness down", 0x70),
        ("Back", 0x224),
        ("Forward", 0x225),
        ("Refresh", 0x227),
        ("Stop loading", 0x226),
        ("Favourites", 0x22a),
        ("Browser home", 0x223),
        ("Search", 0x221),
        ("Mail", 0x18a),
        ("Calculator", 0x192),
        ("My computer", 0x194),
        ("Media player", 0x183),
    ];
    let buttons: [(&str, u8, u8); 8] = [
        ("Left click", 1, 0),
        ("Right click", 2, 0),
        ("Middle click", 4, 0),
        ("Forward button", 8, 0),
        ("Back button", 16, 0),
        ("Left + right click", 3, 0),
        ("Scroll up", 0, 0xff),
        ("Scroll down", 0, 1),
    ];
    if let Some((_, b, w)) = buttons.iter().find(|(l, ..)| *l == label) {
        return Some(mouse(*b, *w));
    }
    media
        .iter()
        .find(|(l, _)| *l == label)
        .map(|(_, u)| consumer(*u))
}

/// What the keys send with nothing written to them.
fn stock(k: &PhysicalKey) -> Sent {
    let u = k.default_base.usage_low;
    if (0xe0..=0xe7).contains(&u) {
        typed(1 << (u - 0xe0), 0)
    } else {
        typed(0, u)
    }
}

/// (name, binding, what has to be sent): the whole picker, every combination
/// of "Hold with" on one key and one modifier on each, and three taps.
fn offered() -> Vec<(String, KeyBinding, Sent)> {
    let set = LegendSet::default();
    let mut out = Vec::new();
    for group in build_catalog(set) {
        for e in &group.entries {
            if e.binding == KeyBinding::unbound() {
                continue;
            }
            // Symbols are labelled by the legend setting.
            let sends = if group.name == "Symbols" {
                typed(0, e.binding.usage_low)
            } else {
                let mut label = e.label.as_str();
                if group.name == "Mouse" && (label == "Back" || label == "Forward") {
                    label = if label == "Back" {
                        "Back button"
                    } else {
                        "Forward button"
                    };
                }
                promised(label).unwrap_or_else(|| panic!("no meaning for {label}"))
            };
            out.push((e.label.clone(), e.binding, sends));
            if e.combinable {
                for (name, bit) in COMBO_MODIFIERS {
                    // All of them on A and F5, one in turn elsewhere.
                    let pick = COMBO_MODIFIERS[out.len() % COMBO_MODIFIERS.len()].1;
                    if bit == pick || e.label == "A" || e.label == "F5" {
                        let b = with_modifiers(e, bit);
                        out.push((
                            format!("{name}+{}", e.label),
                            b,
                            typed(bit, e.binding.usage_low),
                        ));
                    }
                }
            }
        }
    }
    let mut all = KeyBinding::key(4);
    all.modifiers = 0x4f;
    out.push(("all five+A".into(), all, typed(0x4f, 4)));
    out.push((
        "three taps".into(),
        KeyBinding {
            page: KeyPage::TapSequence,
            usage_low: 4,
            usage_high: 5,
            modifiers: 6,
        },
        [typed(0, 4), typed(0, 5), typed(0, 6)].concat(),
    ));
    out
}

/// The keys of a layer the app lets the user change.
fn changeable(layer: Layer) -> Vec<PhysicalKey> {
    layout(Variant::Iso)
        .keys
        .into_iter()
        .filter(|k| k.slot != FN_SLOT && !(layer == Layer::Fn && is_fn_locked(k.slot)))
        .collect()
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn every_offered_binding_sends_what_it_says() {
    let mut board = Board::new();
    let offered = offered();
    let mut wrong = Vec::new();
    for layer in [Layer::Base, Layer::Fn] {
        let keys = changeable(layer);
        for round in offered.chunks(keys.len()) {
            let patches: Vec<_> = keys.iter().zip(round).map(|(k, o)| (k.slot, o.1)).collect();
            board.write(layer, &patches);
            for (k, (name, _, want)) in keys.iter().zip(round) {
                let press: &[usize] = match layer {
                    Layer::Base => &[k.slot],
                    Layer::Fn => &[FN_SLOT, k.slot],
                };
                let got = board.tap(press);
                if got != *want {
                    wrong.push(format!(
                        "{layer:?} {}: {name} sent {got:02x?}, not {want:02x?}",
                        k.label
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{:#?}", wrong);
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn untouched_and_emptied_keys_send_what_the_app_shows() {
    let mut board = Board::new();
    let keys = layout(Variant::Iso).keys;
    let check = |board: &Board| {
        let mut wrong = Vec::new();
        for k in keys.iter().filter(|k| k.slot != FN_SLOT) {
            let got = board.tap(&[k.slot]);
            if got != stock(k) {
                wrong.push(format!("{}: {got:02x?}", k.label));
            }
            // On the Fn layer an empty key is one of three things: built into
            // the keyboard, a named default, or the same as without Fn.
            if fn_default(k.slot).is_some() || is_fn_locked(k.slot) {
                continue;
            }
            let got = board.tap(&[FN_SLOT, k.slot]);
            let want = match fn_media(k.slot) {
                Some(m) => m.sends(),
                None => stock(k),
            };
            if got != want {
                wrong.push(format!("Fn+{}: {got:02x?}, not {want:02x?}", k.label));
            }
        }
        assert!(wrong.is_empty(), "{:#?}", wrong);
    };
    check(&board);
    // Written and then set back to "Default (empty slot)".
    for layer in [Layer::Base, Layer::Fn] {
        let used: Vec<_> = changeable(layer)
            .iter()
            .map(|k| (k.slot, KeyBinding::key(0x73)))
            .collect();
        board.write(layer, &used);
        let empty: Vec<_> = used
            .iter()
            .map(|(s, _)| (*s, KeyBinding::unbound()))
            .collect();
        board.write(layer, &empty);
    }
    check(&board);
}

/// Remapping can't cost the way back: Fn and its built-ins stay, whatever the
/// keys under them are set to.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn remapped_keys_keep_their_fn_built_ins() {
    let mut board = Board::new();
    let keys = changeable(Layer::Base);
    let patches: Vec<_> = keys
        .iter()
        .map(|k| (k.slot, KeyBinding::key(0x73)))
        .collect();
    board.write(Layer::Base, &patches);
    let named = |n: &str| {
        keys.iter()
            .find(|k| fn_default(k.slot).is_some_and(|d| d.name == n))
            .unwrap()
            .slot
    };
    for (name, link) in [
        ("2.4 GHz", 2),
        ("USB mode", 0),
        ("Bluetooth 1", 1),
        ("USB mode", 0),
    ] {
        board.tap(&[FN_SLOT, named(name)]);
        board.emu.lock().run_ms(3000);
        assert_eq!(board.emu.lock().link_mode(), link, "Fn + {name}");
    }
}
