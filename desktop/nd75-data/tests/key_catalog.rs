use nd75_data::catalog::{build_catalog, with_modifiers, CatalogEntry, COMBO_MODIFIERS};
use nd75_data::labels::binding_label;
use nd75_data::legends::LegendSet;
use nd75_data::{KeyBinding, KeyPage};

fn all(set: LegendSet) -> Vec<CatalogEntry> {
    build_catalog(set)
        .into_iter()
        .flat_map(|g| g.entries)
        .collect()
}

#[test]
fn has_iso_keys_f13_f24_numpad_and_menu() {
    let u: Vec<u8> = all(LegendSet::Us)
        .iter()
        .filter(|e| e.binding.page == KeyPage::Keyboard)
        .map(|e| e.binding.usage_low)
        .collect();
    for code in [0x32, 0x64, 0x65, 0x53, 0x58, 0x62, 0x63] {
        assert!(u.contains(&code), "{code:#x}");
    }
    for c in 0x68..=0x73 {
        assert!(u.contains(&c), "{c:#x}");
    }
}

#[test]
fn every_entry_has_a_real_name_never_raw_hex() {
    for set in [LegendSet::Us, LegendSet::Swedish] {
        for e in all(set) {
            assert!(!e.label.starts_with("0x"), "{}", e.label);
            assert!(
                !binding_label(&e.binding, set).contains("0x"),
                "{}",
                e.label
            );
        }
    }
}

#[test]
fn ids_are_unique() {
    let ids: Vec<String> = all(LegendSet::Us).into_iter().map(|e| e.id).collect();
    let set: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(set.len(), ids.len());
}

#[test]
fn modifiers_use_the_modifier_byte_form() {
    let e = all(LegendSet::Us);
    let altgr = e.iter().find(|e| e.label == "AltGr").unwrap();
    // Wire form [2, 0x40, 0, 0]: keyboard page, modifier 0x40, usage 0.
    assert_eq!(
        altgr.binding,
        KeyBinding {
            page: KeyPage::Keyboard,
            usage_low: 0,
            usage_high: 0,
            modifiers: 0x40
        }
    );
}

#[test]
fn leaves_out_fn_and_power_keys() {
    let labels: Vec<String> = all(LegendSet::Us).into_iter().map(|e| e.label).collect();
    for l in ["FN", "Fn", "Power", "Sleep", "Wake"] {
        assert!(!labels.iter().any(|x| x == l), "{l}");
    }
}

#[test]
fn builds_combos() {
    let e = all(LegendSet::Us);
    let c = e.iter().find(|e| e.label == "C").unwrap();
    let ctrl = COMBO_MODIFIERS
        .iter()
        .find(|(n, _)| *n == "Ctrl")
        .unwrap()
        .1;
    let b = with_modifiers(c, ctrl);
    assert_eq!(
        b,
        KeyBinding {
            page: KeyPage::Keyboard,
            usage_low: 6,
            usage_high: 0,
            modifiers: 1
        }
    );
    assert_eq!(binding_label(&b, LegendSet::Us), "CTRL+C");
    // Media keys don't take modifiers.
    let play = e.iter().find(|e| e.label == "Play/pause").unwrap();
    assert_eq!(with_modifiers(play, ctrl), play.binding);
}

#[test]
fn shows_swedish_legends_for_the_symbol_keys() {
    let labels: Vec<String> = all(LegendSet::Swedish)
        .into_iter()
        .map(|e| e.label)
        .collect();
    for l in ["Ö", "Ä", "Å"] {
        assert!(labels.iter().any(|x| x == l), "{l}");
    }
}
