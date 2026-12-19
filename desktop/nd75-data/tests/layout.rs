use nd75_data::labels::{binding_label, binding_raw, is_unbound};
use nd75_data::layout::{
    layout, row_y, LayoutDef, PhysicalKey, Variant, FN_SLOT, ISO_ENTER_BOTTOM,
};
use nd75_data::legends::{printed_legend, LegendSet};
use nd75_data::{KeyBinding, KeyPage};

const ISO_HASH_SLOT: usize = 6 * 16 + 11;
const ISO_LESS_SLOT: usize = 6 * 16 + 12;
const ANSI_BACKSLASH_SLOT: usize = 4 * 16 + 3;

// page.pageNumber of every key in the official ISO export, row by row.
const OFFICIAL_ROWS: [&[&str]; 6] = [
    &[
        "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "0.10", "0.11", "0.12",
        "0.13", "7.7", "7.4",
    ],
    &[
        "1.3", "1.4", "1.5", "1.6", "1.7", "1.8", "1.9", "1.10", "1.11", "1.12", "1.13", "1.14",
        "1.15", "6.7", "7.6",
    ],
    &[
        "2.5", "2.6", "2.7", "2.8", "2.9", "2.10", "2.11", "2.12", "2.13", "2.14", "2.15", "3.0",
        "3.1", "4.3", "7.9",
    ],
    &[
        "3.7", "3.8", "3.9", "3.10", "3.11", "3.12", "3.13", "3.14", "3.15", "4.0", "4.1", "4.2",
        "5.5", "6.11",
    ],
    &[
        "4.9", "4.10", "4.11", "4.12", "4.13", "4.14", "4.15", "5.0", "5.1", "5.2", "5.3", "5.4",
        "6.5",
    ],
    &[
        "5.11", "5.12", "5.13", "5.14", "6.0", "6.2", "6.3", "6.4", "6.6",
    ],
];

fn id(k: &PhysicalKey) -> String {
    format!("{}.{}", k.page, k.page_number)
}
fn iso() -> LayoutDef {
    layout(Variant::Iso)
}
fn ansi() -> LayoutDef {
    layout(Variant::Ansi)
}
fn slot(d: &LayoutDef, s: usize) -> &PhysicalKey {
    d.keys.iter().find(|k| k.slot == s).unwrap()
}

#[test]
fn iso_uses_exactly_the_official_slots_minus_the_ansi_backslash() {
    let mut expected: Vec<String> = OFFICIAL_ROWS
        .iter()
        .flat_map(|r| r.iter())
        .filter(|s| **s != "4.3")
        .map(|s| s.to_string())
        .collect();
    // The `<` key (slot 108) is not in the official layout.
    expected.push("6.12".into());
    expected.sort();
    let mut got: Vec<String> = iso().keys.iter().map(id).collect();
    got.sort();
    assert_eq!(got, expected);
}

#[test]
fn ansi_uses_exactly_the_official_slots_minus_the_iso_hash() {
    let mut expected: Vec<String> = OFFICIAL_ROWS
        .iter()
        .flat_map(|r| r.iter())
        .filter(|s| **s != "6.11")
        .map(|s| s.to_string())
        .collect();
    expected.sort();
    let mut got: Vec<String> = ansi().keys.iter().map(id).collect();
    got.sort();
    assert_eq!(got, expected);
}

#[test]
fn unique_slots_match_page_times_16_plus_number() {
    for d in [ansi(), iso()] {
        let mut slots: Vec<usize> = d.keys.iter().map(|k| k.slot).collect();
        slots.sort();
        slots.dedup();
        assert_eq!(slots.len(), d.keys.len());
        for k in &d.keys {
            assert_eq!(k.slot, k.page as usize * 16 + k.page_number as usize);
        }
    }
}

#[test]
fn iso_key_after_quote_and_no_ansi_backslash() {
    let d = iso();
    let mut home: Vec<&PhysicalKey> = d.keys.iter().filter(|k| k.row == 3).collect();
    home.sort_by_key(|k| k.col);
    let tail: Vec<String> = home[home.len() - 2..].iter().map(|k| id(k)).collect();
    assert_eq!(tail, ["4.2", "6.11"]);
    assert_eq!(slot(&d, ISO_HASH_SLOT).col, 51);
    assert!(!d.keys.iter().any(|k| k.slot == ANSI_BACKSLASH_SLOT));
    assert!(!ansi().keys.iter().any(|k| k.slot == ISO_HASH_SLOT));
    assert_eq!(slot(&d, ISO_HASH_SLOT).default_base, KeyBinding::key(0x32));
}

#[test]
fn iso_enter_is_5_5_in_rows_2_3() {
    let d = iso();
    let e = slot(&d, 5 * 16 + 5);
    assert_eq!((e.row, e.col, e.width, e.iso_enter), (2, 54, 6, true));
    let a = ansi();
    let ae = slot(&a, 5 * 16 + 5);
    assert_eq!((ae.row, ae.col, ae.width, ae.iso_enter), (3, 51, 9, false));
}

#[test]
fn iso_left_shift_split_with_the_less_key_on_slot_108_sending_0x64() {
    let d = iso();
    let shift = slot(&d, 4 * 16 + 9);
    let z = slot(&d, 4 * 16 + 10);
    assert_eq!((shift.row, shift.col, shift.width), (4, 0, 5));
    assert!(d.fixed_keys.is_empty());
    let f = slot(&d, ISO_LESS_SLOT);
    assert_eq!((f.row, f.col, f.width), (4, 5, 4));
    assert_eq!(f.default_base, KeyBinding::key(0x64));
    assert_eq!(z.col, 9);
}

#[test]
fn top_row_ends_del_then_ins() {
    for d in [ansi(), iso()] {
        let mut r0: Vec<&PhysicalKey> = d.keys.iter().filter(|k| k.row == 0).collect();
        r0.sort_by_key(|k| k.col);
        assert_eq!(r0.len(), 15);
        assert_eq!((r0[13].label, r0[13].slot), ("DEL", 7 * 16 + 7));
        assert_eq!((r0[14].label, r0[14].slot), ("INS", 7 * 16 + 4));
        assert_eq!(r0[13].default_base, KeyBinding::key(0x4c));
        assert_eq!(r0[14].default_base, KeyBinding::key(0x49));
        assert_eq!(r0[0].fn_label, Some("Reset"));
    }
}

#[test]
fn fn_key_is_slot_6_0() {
    assert_eq!(FN_SLOT, 96);
    for d in [ansi(), iso()] {
        let k = slot(&d, FN_SLOT);
        assert_eq!((k.label, k.row, k.col, k.width), ("FN", 5, 40, 5));
    }
}

#[test]
fn matches_key_positions_measured_from_a_photo() {
    // [row, label, start in u, width in u], 1u = 4 units.
    let measured: [(u8, &str, f32, f32); 25] = [
        (0, "ESC", 0.0, 1.0),
        (0, "F1", 1.25, 1.0),
        (0, "F4", 4.25, 1.0),
        (0, "F5", 5.5, 1.0),
        (0, "F8", 8.5, 1.0),
        (0, "F9", 9.75, 1.0),
        (0, "F12", 12.75, 1.0),
        (0, "DEL", 14.0, 1.0),
        (0, "INS", 15.0, 1.0),
        (1, "BACKSPACE", 13.0, 2.0),
        (1, "PGUP", 15.0, 1.0),
        (2, "TAB", 0.0, 1.5),
        (2, "ENTER", 13.5, 1.5),
        (2, "PGDN", 15.0, 1.0),
        (3, "CAPS", 0.0, 1.75),
        (3, "#", 12.75, 1.0),
        (4, "SHIFT", 0.0, 1.25),
        (4, "Z", 2.25, 1.0),
        (4, "\u{2191}", 14.0, 1.0),
        (5, "CTRL", 0.0, 1.25),
        (5, "SPACE", 3.75, 6.25),
        (5, "FN", 10.0, 1.25),
        (5, "\u{2190}", 13.0, 1.0),
        (5, "\u{2193}", 14.0, 1.0),
        (5, "\u{2192}", 15.0, 1.0),
    ];
    let d = iso();
    for (row, label, start, width) in measured {
        let k = d
            .keys
            .iter()
            .find(|k| k.row == row && k.label == label)
            .unwrap_or_else(|| panic!("{label}"));
        assert_eq!(
            (k.col as f32 / 4.0, k.width as f32 / 4.0),
            (start, width),
            "{label}"
        );
    }
    let rshift = d
        .keys
        .iter()
        .filter(|k| k.label == "SHIFT")
        .find(|k| k.col > 0)
        .unwrap();
    assert_eq!(
        (rshift.col as f32 / 4.0, rshift.width as f32 / 4.0),
        (12.25, 1.75)
    );
    // The LCD fills the right column beside rows 3-4.
    assert!(!d
        .keys
        .iter()
        .any(|k| k.col == 60 && (k.row == 3 || k.row == 4)));
}

#[test]
fn never_overlaps_keys_within_a_row() {
    for d in [ansi(), iso()] {
        for row in 0..6u8 {
            let mut spans: Vec<(u16, u16)> = Vec::new();
            spans.extend(
                d.keys
                    .iter()
                    .filter(|k| k.row == row)
                    .map(|k| (k.col, k.col + k.width)),
            );
            spans.extend(
                d.fixed_keys
                    .iter()
                    .filter(|f| f.row == row)
                    .map(|f| (f.col, f.col + f.width)),
            );
            spans.extend(
                d.keys
                    .iter()
                    .filter(|k| k.iso_enter && k.row + 1 == row)
                    .map(|k| (k.col + k.width - ISO_ENTER_BOTTOM, k.col + k.width)),
            );
            spans.sort();
            for w in spans.windows(2) {
                assert!(w[1].0 >= w[0].1, "{:?} row {row}", d.variant);
            }
        }
    }
}

#[test]
fn ansi_is_unchanged() {
    let a = ansi();
    assert_eq!(a.name, "ANSI");
    assert!(!a.keys.iter().any(|k| k.slot == ISO_HASH_SLOT));
    assert!(a.keys.iter().any(|k| k.slot == ANSI_BACKSLASH_SLOT));
    assert!(a.fixed_keys.is_empty());
    assert_eq!(a.keys.len(), 80);
    assert_eq!(iso().keys.len(), 81);
    assert_eq!((a.width, a.height, a.f_row_gap), (64, 25, 1));
    let i = iso();
    assert_eq!((i.name, i.width, i.height, i.f_row_gap), ("ISO", 64, 25, 1));
    assert_eq!(
        (a.screen.col, a.screen.y, a.screen.width, a.screen.height),
        (60.5, 14.5, 3.0, 5.0)
    );
}

#[test]
fn row_y_includes_gap_under_function_row() {
    let d = ansi();
    assert_eq!(row_y(&d, 0), 0);
    assert_eq!(row_y(&d, 1), 5);
    assert_eq!(row_y(&d, 5), 21);
}

#[test]
fn swedish_legends_on_default_set() {
    assert_eq!(LegendSet::default(), LegendSet::Swedish);
    let d = iso();
    let sv = |s: usize| printed_legend(slot(&d, s), LegendSet::Swedish);
    assert_eq!(sv(4 * 16 + 1).label, "Ö");
    assert_eq!(sv(4 * 16 + 2).label, "Ä");
    assert_eq!(sv(3 * 16).label, "Å");
    assert_eq!(sv(ISO_HASH_SLOT).label, "'");
    assert_eq!(
        printed_legend(slot(&d, 4 * 16 + 1), LegendSet::Us).label,
        ";"
    );
    assert_eq!(
        printed_legend(slot(&d, 4 * 16 + 1), LegendSet::Us)
            .sublabel
            .as_deref(),
        Some(":")
    );
    assert_eq!(
        printed_legend(slot(&d, 4 * 16 + 11), LegendSet::Swedish).label,
        "X"
    );
    let f = printed_legend(slot(&d, ISO_LESS_SLOT), LegendSet::Swedish);
    assert_eq!((f.label.as_str(), f.altgr.as_deref()), ("<", Some("|")));
}

fn kb(page: KeyPage, lo: u8, hi: u8, m: u8) -> KeyBinding {
    KeyBinding {
        page,
        usage_low: lo,
        usage_high: hi,
        modifiers: m,
    }
}

#[test]
fn labels_for_read_keymaps() {
    let us = LegendSet::Us;
    assert_eq!(
        binding_label(&kb(KeyPage::Keyboard, 0, 0, 0x40), us),
        "ALTGR"
    );
    assert_eq!(binding_label(&KeyBinding::unbound(), us), "\u{2014}");
    assert!(is_unbound(&KeyBinding::unbound()));
    assert_eq!(binding_label(&KeyBinding::key(0x04), us), "A");
    assert_eq!(binding_label(&KeyBinding::key(0x32), us), "#");
    assert_eq!(binding_label(&kb(KeyPage::Keyboard, 6, 0, 1), us), "CTRL+C");
    assert_eq!(
        binding_label(&kb(KeyPage::Consumer, 0xe9, 0, 0), us),
        "VOL+"
    );
    assert_eq!(binding_label(&kb(KeyPage::Consumer, 0x23, 2, 0), us), "WWW");
    assert_eq!(
        binding_label(&kb(KeyPage::Consumer, 0x99, 2, 0), us),
        "CC 0x0299"
    );
    assert_eq!(
        binding_label(&kb(KeyPage::Mouse, 2, 0, 0), us),
        "Right click"
    );
    assert_eq!(
        binding_label(&kb(KeyPage::Mouse, 0xff, 3, 0), us),
        "Scroll up"
    );
    assert_eq!(binding_label(&kb(KeyPage::Macro, 0, 0, 0), us), "Macro 1");
    assert_eq!(binding_label(&KeyBinding::key(0x6b), us), "F16");
    assert_eq!(binding_label(&KeyBinding::key(0x5a), us), "NUM 2");
    assert_eq!(
        binding_raw(&kb(KeyPage::Keyboard, 4, 0, 0x40)),
        "keyboard 0x04 mod 0x40"
    );
    assert_eq!(
        binding_raw(&kb(KeyPage::Consumer, 0x23, 2, 0)),
        "consumer 0x0223"
    );
}

#[test]
fn uses_swedish_legends_for_character_keys() {
    let sv = LegendSet::Swedish;
    assert_eq!(binding_label(&KeyBinding::key(0x33), sv), "Ö");
    assert_eq!(binding_label(&KeyBinding::key(0x34), sv), "Ä");
    assert_eq!(binding_label(&KeyBinding::key(0x2f), sv), "Å");
    assert_eq!(binding_label(&KeyBinding::key(0x33), LegendSet::Us), ";");
    assert_eq!(binding_label(&KeyBinding::key(0x04), sv), "A");
}
