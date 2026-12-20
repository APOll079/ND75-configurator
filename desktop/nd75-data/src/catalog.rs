//! Port of `key-catalog.ts`: everything a key can be set to.
use crate::labels::binding_label;
use crate::legends::LegendSet;
use crate::{KeyBinding, KeyPage};
use nd75_protocol::keycodes::MOUSE_WHEEL;

#[derive(Clone, Debug)]
pub struct CatalogEntry {
    pub id: String,
    pub label: String,
    pub binding: KeyBinding,
    /// Ctrl/Shift/Alt/Win/AltGr can be added.
    pub combinable: bool,
    pub note: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CatalogGroup {
    pub name: &'static str,
    pub note: Option<&'static str>,
    pub entries: Vec<CatalogEntry>,
}

/// (label, modifier bit) offered as "Hold with".
pub const COMBO_MODIFIERS: [(&str, u8); 5] = [
    ("Ctrl", 0x01),
    ("Shift", 0x02),
    ("Alt", 0x04),
    ("Win", 0x08),
    ("AltGr", 0x40),
];

fn key_entry(
    set: LegendSet,
    code: u8,
    id: &str,
    label: Option<&str>,
    note: Option<&str>,
) -> CatalogEntry {
    let binding = KeyBinding::key(code);
    CatalogEntry {
        id: id.to_string(),
        label: label
            .map(str::to_string)
            .unwrap_or_else(|| binding_label(&binding, set)),
        binding,
        combinable: true,
        note: note.map(str::to_string),
    }
}

fn plain(id: String, label: &str, binding: KeyBinding) -> CatalogEntry {
    CatalogEntry {
        id,
        label: label.to_string(),
        binding,
        combinable: false,
        note: None,
    }
}

fn consumer(low: u8, high: u8) -> KeyBinding {
    KeyBinding {
        page: KeyPage::Consumer,
        usage_low: low,
        usage_high: high,
        modifiers: 0,
    }
}

fn mouse(button: u8, sub: u8) -> KeyBinding {
    KeyBinding {
        page: KeyPage::Mouse,
        usage_low: button,
        usage_high: sub,
        modifiers: 0,
    }
}

fn cc_group(name: &'static str, items: &[(&str, u8, u8)]) -> CatalogGroup {
    CatalogGroup {
        name,
        note: None,
        entries: items
            .iter()
            .map(|(l, lo, hi)| plain(format!("cc-{l}"), l, consumer(*lo, *hi)))
            .collect(),
    }
}

/// Everything a key can be set to, grouped for the picker; labels follow `set`.
pub fn build_catalog(set: LegendSet) -> Vec<CatalogGroup> {
    let k = |code: u8, id: &str, label: Option<&str>, note: Option<&str>| {
        key_entry(set, code, id, label, note)
    };
    let by_code = |code: u8| k(code, &format!("k{code}"), None, None);
    let group = |name, note, entries| CatalogGroup {
        name,
        note,
        entries,
    };

    // Modifiers, stored as a modifier byte with no key (as the official tool does).
    let modifiers = [
        ("Ctrl", 0x01u8),
        ("Shift", 0x02),
        ("Alt", 0x04),
        ("Win", 0x08),
        ("Right Ctrl", 0x10),
        ("Right Shift", 0x20),
        ("AltGr", 0x40),
        ("Right Win", 0x80),
    ];

    let mut numpad = vec![
        k(0x53, "numlk", Some("Num Lock"), None),
        k(0x54, "np/", Some("Num /"), None),
        k(0x55, "np*", Some("Num *"), None),
        k(0x56, "np-", Some("Num \u{2212}"), None),
        k(0x57, "np+", Some("Num +"), None),
        k(0x58, "npent", Some("Num Enter"), None),
    ];
    for (i, c) in (0x59u8..=0x62).enumerate() {
        let n = (i + 1) % 10;
        numpad.push(k(c, &format!("np{n}"), Some(&format!("Num {n}")), None));
    }
    numpad.push(k(0x63, "np.", Some("Num ."), None));

    vec![
        group("Letters", None, (0x04..=0x1d).map(by_code).collect()),
        group("Numbers", None, (0x1e..=0x27).map(by_code).collect()),
        group(
            "Symbols",
            Some("Labels follow your legend setting; the OS keyboard layout decides the character."),
            vec![
                by_code(0x35),
                by_code(0x2d),
                by_code(0x2e),
                by_code(0x2f),
                by_code(0x30),
                k(0x31, "k49", None, Some("ANSI backslash key")),
                by_code(0x33),
                by_code(0x34),
                k(0x32, "k50", None, Some("ISO key next to Enter")),
                by_code(0x36),
                by_code(0x37),
                by_code(0x38),
                k(0x64, "k100", None, Some("ISO key left of Z")),
            ],
        ),
        group(
            "Editing",
            None,
            vec![
                k(0x29, "esc", Some("Esc"), None),
                k(0x2b, "tab", Some("Tab"), None),
                k(0x39, "caps", Some("Caps Lock"), None),
                k(0x2c, "space", Some("Space"), None),
                k(0x28, "enter", Some("Enter"), None),
                k(0x2a, "bksp", Some("Backspace"), None),
                k(0x4c, "del", Some("Delete"), None),
                k(0x49, "ins", Some("Insert"), None),
                k(0x65, "menu", Some("Menu"), Some("Context menu key")),
            ],
        ),
        group(
            "Navigation",
            None,
            vec![
                k(0x4a, "home", Some("Home"), None),
                k(0x4d, "end", Some("End"), None),
                k(0x4b, "pgup", Some("Page Up"), None),
                k(0x4e, "pgdn", Some("Page Down"), None),
                k(0x52, "up", Some("\u{2191}"), None),
                k(0x51, "down", Some("\u{2193}"), None),
                k(0x50, "left", Some("\u{2190}"), None),
                k(0x4f, "right", Some("\u{2192}"), None),
                k(0x46, "prtsc", Some("Print Screen"), None),
                k(0x47, "scrlk", Some("Scroll Lock"), None),
                k(0x48, "pause", Some("Pause"), None),
            ],
        ),
        group(
            "F1\u{2013}F12",
            None,
            (0x3au8..=0x45)
                .enumerate()
                .map(|(i, c)| k(c, &format!("f{}", i + 1), Some(&format!("F{}", i + 1)), None))
                .collect(),
        ),
        group(
            "F13\u{2013}F24",
            Some("Standard USB codes, not in Chilkey\u{2019}s own list. Handy for desktop shortcuts."),
            (0x68u8..=0x73)
                .enumerate()
                .map(|(i, c)| k(c, &format!("f{}", i + 13), Some(&format!("F{}", i + 13)), None))
                .collect(),
        ),
        group(
            "Modifiers",
            Some("Stored as a modifier byte, the same way the official tool stores AltGr."),
            modifiers
                .iter()
                .map(|(label, bit)| CatalogEntry {
                    id: format!("mod{bit}"),
                    label: label.to_string(),
                    binding: KeyBinding { modifiers: *bit, ..KeyBinding::key(0) },
                    combinable: false,
                    note: None,
                })
                .collect(),
        ),
        group("Numpad", None, numpad),
        cc_group(
            "Media",
            &[
                ("Play/pause", 0xcd, 0),
                ("Next track", 0xb5, 0),
                ("Previous track", 0xb6, 0),
                ("Fast forward", 0xb3, 0),
                ("Rewind", 0xb4, 0),
                ("Eject", 0xb8, 0),
                ("Stop", 0xb7, 0),
                ("Mute", 0xe2, 0),
                ("Volume up", 0xe9, 0),
                ("Volume down", 0xea, 0),
            ],
        ),
        cc_group(
            "Screen brightness",
            &[("Brightness up", 0x6f, 0), ("Brightness down", 0x70, 0)],
        ),
        cc_group(
            "Browser and apps",
            &[
                ("Back", 0x24, 0x02),
                ("Forward", 0x25, 0x02),
                ("Refresh", 0x27, 0x02),
                ("Stop loading", 0x26, 0x02),
                ("Favourites", 0x2a, 0x02),
                ("Browser home", 0x23, 0x02),
                ("Search", 0x21, 0x02),
                ("Mail", 0x8a, 0x01),
                ("Calculator", 0x92, 0x01),
                ("My computer", 0x94, 0x01),
                ("Media player", 0x83, 0x01),
            ],
        ),
        group(
            "Mouse",
            None,
            [
                ("Left click", 0x01u8, 0u8),
                ("Middle click", 0x04, 0),
                ("Right click", 0x02, 0),
                ("Scroll up", 0xff, MOUSE_WHEEL),
                ("Scroll down", 0x01, MOUSE_WHEEL),
                ("Back", 0x10, 0),
                ("Forward", 0x08, 0),
            ]
            .iter()
            .map(|(l, b, sub)| plain(format!("m-{l}"), l, mouse(*b, *sub)))
            .chain(std::iter::once({
                // The Windows driver's "Double Click" sends mask 03 (Left and
                // Right together); no timing is involved.
                let mut e = plain("m-Double click".into(), "Double click", mouse(0x03, 0));
                e.note = Some(
                    "Sends Left and Right together, as the Windows driver does. Not a timed double click.".into(),
                );
                e
            }))
            .collect(),
        ),
        group(
            "Other",
            None,
            vec![
                CatalogEntry {
                id: "empty".into(),
                label: "Default (empty slot)".into(),
                binding: KeyBinding::unbound(),
                combinable: false,
                note: Some(
                    "Writes 00 00 00 00. Your export stores unchanged keys this way, so this most likely means \"firmware default\"."
                        .into(),
                ),
            },
            ],
        ),
    ]
}

/// Other names people type for an entry, matched by catalog id.
const ALIASES: &[(&str, &str)] = &[
    ("esc", "escape"),
    ("enter", "return"),
    ("bksp", "backspace bksp"),
    ("del", "delete"),
    ("ins", "insert"),
    ("caps", "capslock capital"),
    ("pgup", "pageup pgup"),
    ("pgdn", "pagedown pgdn"),
    ("prtsc", "prtscn printscreen prtscr sysrq"),
    ("scrlk", "scrolllock"),
    ("pause", "break"),
    ("menu", "context apps"),
    ("up", "arrow"),
    ("down", "arrow"),
    ("left", "arrow"),
    ("right", "arrow"),
    ("mod1", "control left ctrl lctrl"),
    ("mod2", "left shift lshift"),
    ("mod4", "left alt lalt"),
    ("mod8", "windows super meta cmd left win lwin"),
    ("mod16", "rctrl control"),
    ("mod32", "rshift"),
    ("mod64", "alt gr ralt"),
    ("mod128", "rwin windows super"),
    ("cc-Play/pause", "playpause"),
    ("cc-Next track", "skip"),
    ("cc-Previous track", "prev back"),
    ("cc-Volume up", "vol louder"),
    ("cc-Volume down", "vol quieter"),
    ("cc-Mute", "silence"),
    ("cc-Search", "find"),
    ("cc-Stop loading", "browser web stop"),
    ("cc-Refresh", "reload browser web"),
    ("cc-Back", "browser web"),
    ("cc-Forward", "browser web"),
    ("cc-Favourites", "favorites bookmarks browser web"),
    ("cc-Calculator", "calc"),
    ("empty", "none unbound clear"),
];

/// Does `query` find this entry? Case-insensitive; every word has to match
/// the label, the id or an alias ("esc", "vol", "play", "return").
pub fn entry_matches(e: &CatalogEntry, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let alias = ALIASES
        .iter()
        .filter(|(id, _)| *id == e.id)
        .map(|(_, a)| *a)
        .collect::<Vec<_>>()
        .join(" ");
    let hay = format!("{} {} {alias}", e.label, e.id).to_lowercase();
    q.split_whitespace().all(|w| hay.contains(w))
}

/// Apply combo modifiers to a plain keyboard binding.
pub fn with_modifiers(entry: &CatalogEntry, modifiers: u8) -> KeyBinding {
    if !entry.combinable || modifiers == 0 {
        return entry.binding;
    }
    KeyBinding {
        modifiers,
        ..KeyBinding::key(entry.binding.usage_low)
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;
    use crate::legends::LegendSet;

    fn find(q: &str) -> Vec<String> {
        build_catalog(LegendSet::default())
            .iter()
            .flat_map(|g| g.entries.iter())
            .filter(|e| entry_matches(e, q))
            .map(|e| e.label.clone())
            .collect()
    }

    #[test]
    fn labels_ids_and_case() {
        assert_eq!(find("ESC"), vec!["Esc"]);
        assert!(find("vol").contains(&"Volume up".to_string()));
        assert!(find("PLAY").contains(&"Play/pause".to_string()));
        assert_eq!(find("f13"), vec!["F13"]);
        assert_eq!(
            find("").len(),
            build_catalog(LegendSet::default())
                .iter()
                .map(|g| g.entries.len())
                .sum::<usize>()
        );
    }

    #[test]
    fn double_click_is_the_drivers_left_plus_right() {
        let e = build_catalog(LegendSet::default())
            .into_iter()
            .flat_map(|g| g.entries)
            .find(|e| e.id == "m-Double click")
            .unwrap();
        assert_eq!(
            nd75_protocol::keymap::encode_binding(&e.binding),
            [1, 1, 3, 0]
        );
        assert_eq!(
            binding_label(&e.binding, LegendSet::default()),
            "Double click"
        );
    }

    #[test]
    fn web_keys_are_consumer_usages() {
        let all: Vec<CatalogEntry> = build_catalog(LegendSet::default())
            .into_iter()
            .flat_map(|g| g.entries)
            .collect();
        for (id, usage) in [
            ("cc-Refresh", 0x227u16),
            ("cc-Stop loading", 0x226),
            ("cc-Back", 0x224),
            ("cc-Forward", 0x225),
            ("cc-Favourites", 0x22a),
            ("cc-Search", 0x221),
        ] {
            let e = all.iter().find(|e| e.id == id).expect(id);
            assert_eq!(
                nd75_protocol::keymap::encode_binding(&e.binding),
                [3, usage as u8, (usage >> 8) as u8, 0],
                "{id}"
            );
        }
        assert!(find("favorites").contains(&"Favourites".to_string()));
        let mut ids: Vec<_> = all.iter().map(|e| e.id.as_str()).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "ids are unique");
    }

    #[test]
    fn aliases_and_words() {
        assert!(find("return").contains(&"Enter".to_string()));
        assert!(find("backspace").contains(&"Backspace".to_string()));
        assert!(find("windows").contains(&"Win".to_string()));
        assert_eq!(find("volume down"), vec!["Volume down"]);
        assert!(find("zzzz").is_empty());
    }
}
