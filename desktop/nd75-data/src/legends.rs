//! Port of `legends.ts`.
use crate::layout::{FixedKey, PhysicalKey};
use crate::KeyPage;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legend {
    pub label: String,
    pub sublabel: Option<String>,
    pub altgr: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LegendSet {
    Us,
    #[default]
    Swedish,
    German,
    Uk,
    French,
    Norwegian,
    Danish,
    Finnish,
}
impl LegendSet {
    pub const ALL: [LegendSet; 8] = [
        Self::Swedish,
        Self::Danish,
        Self::Finnish,
        Self::Norwegian,
        Self::French,
        Self::German,
        Self::Uk,
        Self::Us,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Us => "US",
            Self::Swedish => "Swedish",
            Self::German => "German",
            Self::Uk => "UK",
            Self::French => "French",
            Self::Norwegian => "Norwegian",
            Self::Danish => "Danish",
            Self::Finnish => "Finnish",
        }
    }

    /// Short code for saving the choice.
    pub fn key(self) -> &'static str {
        match self {
            Self::Us => "us",
            Self::Swedish => "sv",
            Self::German => "de",
            Self::Uk => "uk",
            Self::French => "fr",
            Self::Norwegian => "no",
            Self::Danish => "da",
            Self::Finnish => "fi",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.key() == s)
    }
}

fn leg(label: &str, sublabel: Option<&str>, altgr: Option<&str>) -> Legend {
    Legend {
        label: label.into(),
        sublabel: sublabel.map(Into::into),
        altgr: altgr.map(Into::into),
    }
}

type Entry = (&'static str, Option<&'static str>, Option<&'static str>);

/// Override for a HID keyboard usage, if this set has one. Each entry is
/// (what the key types, what it types with Shift, what it types with AltGr),
/// as printed on the cap. `None` means the key matches the US cap.
///
/// Usages 0x31 (ANSI backslash) and 0x32 (ISO key next to Enter) are the same
/// key to the OS, so both get the same legend.
pub fn by_usage(set: LegendSet, usage: u8) -> Option<Legend> {
    let (l, s, a) = match set {
        LegendSet::Us => return None,
        LegendSet::Swedish | LegendSet::Finnish => swedish(usage)?,
        LegendSet::German => german(usage)?,
        LegendSet::Uk => uk(usage)?,
        LegendSet::French => french(usage)?,
        LegendSet::Norwegian => norwegian(usage)?,
        LegendSet::Danish => danish(usage)?,
    };
    Some(leg(l, s, a))
}

fn swedish(usage: u8) -> Option<Entry> {
    Some(match usage {
        0x35 => ("§", Some("½"), None),
        0x1e => ("1", Some("!"), None),
        0x1f => ("2", Some("\""), Some("@")),
        0x20 => ("3", Some("#"), Some("£")),
        0x21 => ("4", Some("¤"), Some("$")),
        0x22 => ("5", Some("%"), Some("€")),
        0x23 => ("6", Some("&"), None),
        0x24 => ("7", Some("/"), Some("{")),
        0x25 => ("8", Some("("), Some("[")),
        0x26 => ("9", Some(")"), Some("]")),
        0x27 => ("0", Some("="), Some("}")),
        0x2d => ("+", Some("?"), Some("\\")),
        0x2e => ("´", Some("`"), None),
        0x2f => ("Å", None, None),
        0x30 => ("¨", Some("^"), Some("~")),
        0x31 | 0x32 => ("'", Some("*"), None),
        0x33 => ("Ö", None, None),
        0x34 => ("Ä", None, None),
        0x64 => ("<", Some(">"), Some("|")),
        0x36 => (",", Some(";"), None),
        0x37 => (".", Some(":"), None),
        0x38 => ("-", Some("_"), None),
        _ => return None,
    })
}

fn german(usage: u8) -> Option<Entry> {
    Some(match usage {
        0x35 => ("^", Some("°"), None),
        0x1e => ("1", Some("!"), None),
        0x1f => ("2", Some("\""), Some("²")),
        0x20 => ("3", Some("§"), Some("³")),
        0x21 => ("4", Some("$"), None),
        0x22 => ("5", Some("%"), None),
        0x23 => ("6", Some("&"), None),
        0x24 => ("7", Some("/"), Some("{")),
        0x25 => ("8", Some("("), Some("[")),
        0x26 => ("9", Some(")"), Some("]")),
        0x27 => ("0", Some("="), Some("}")),
        0x2d => ("ß", Some("?"), Some("\\")),
        0x2e => ("´", Some("`"), None),
        0x2f => ("Ü", None, None),
        0x30 => ("+", Some("*"), Some("~")),
        0x31 | 0x32 => ("#", Some("'"), None),
        0x33 => ("Ö", None, None),
        0x34 => ("Ä", None, None),
        0x64 => ("<", Some(">"), Some("|")),
        0x36 => (",", Some(";"), None),
        0x37 => (".", Some(":"), None),
        0x38 => ("-", Some("_"), None),
        // QWERTZ
        0x1c => ("Z", None, None),
        0x1d => ("Y", None, None),
        _ => return None,
    })
}

fn uk(usage: u8) -> Option<Entry> {
    Some(match usage {
        0x35 => ("`", Some("¬"), Some("¦")),
        0x1f => ("2", Some("\""), None),
        0x20 => ("3", Some("£"), None),
        0x21 => ("4", Some("$"), Some("€")),
        0x31 | 0x32 => ("#", Some("~"), None),
        0x34 => ("'", Some("@"), None),
        0x64 => ("\\", Some("|"), None),
        _ => return None,
    })
}

fn french(usage: u8) -> Option<Entry> {
    // AZERTY: the digit row types symbols, Shift gives the digits.
    Some(match usage {
        0x35 => ("²", None, None),
        0x1e => ("&", Some("1"), None),
        0x1f => ("é", Some("2"), Some("~")),
        0x20 => ("\"", Some("3"), Some("#")),
        0x21 => ("'", Some("4"), Some("{")),
        0x22 => ("(", Some("5"), Some("[")),
        0x23 => ("-", Some("6"), Some("|")),
        0x24 => ("è", Some("7"), Some("`")),
        0x25 => ("_", Some("8"), Some("\\")),
        0x26 => ("ç", Some("9"), Some("^")),
        0x27 => ("à", Some("0"), Some("@")),
        0x2d => (")", Some("°"), Some("]")),
        0x2e => ("=", Some("+"), Some("}")),
        0x2f => ("^", Some("¨"), None),
        0x30 => ("$", Some("£"), Some("¤")),
        0x31 | 0x32 => ("*", Some("µ"), None),
        0x33 => ("M", None, None),
        0x34 => ("ù", Some("%"), None),
        0x64 => ("<", Some(">"), None),
        0x36 => (";", Some("."), None),
        0x37 => (":", Some("/"), None),
        0x38 => ("!", Some("§"), None),
        0x04 => ("Q", None, None),
        0x14 => ("A", None, None),
        0x1a => ("Z", None, None),
        0x1d => ("W", None, None),
        0x10 => (",", Some("?"), None),
        _ => return None,
    })
}

fn norwegian(usage: u8) -> Option<Entry> {
    Some(match usage {
        0x35 => ("|", Some("§"), None),
        0x1e => ("1", Some("!"), None),
        0x1f => ("2", Some("\""), Some("@")),
        0x20 => ("3", Some("#"), Some("£")),
        0x21 => ("4", Some("¤"), Some("$")),
        0x22 => ("5", Some("%"), Some("€")),
        0x23 => ("6", Some("&"), None),
        0x24 => ("7", Some("/"), Some("{")),
        0x25 => ("8", Some("("), Some("[")),
        0x26 => ("9", Some(")"), Some("]")),
        0x27 => ("0", Some("="), Some("}")),
        0x2d => ("+", Some("?"), None),
        0x2e => ("\\", Some("`"), Some("´")),
        0x2f => ("Å", None, None),
        0x30 => ("¨", Some("^"), Some("~")),
        0x31 | 0x32 => ("'", Some("*"), None),
        0x33 => ("Ø", None, None),
        0x34 => ("Æ", None, None),
        0x64 => ("<", Some(">"), None),
        0x36 => (",", Some(";"), None),
        0x37 => (".", Some(":"), None),
        0x38 => ("-", Some("_"), None),
        _ => return None,
    })
}

fn danish(usage: u8) -> Option<Entry> {
    Some(match usage {
        0x35 => ("½", Some("§"), None),
        0x1e => ("1", Some("!"), None),
        0x1f => ("2", Some("\""), Some("@")),
        0x20 => ("3", Some("#"), Some("£")),
        0x21 => ("4", Some("¤"), Some("$")),
        0x22 => ("5", Some("%"), Some("€")),
        0x23 => ("6", Some("&"), None),
        0x24 => ("7", Some("/"), Some("{")),
        0x25 => ("8", Some("("), Some("[")),
        0x26 => ("9", Some(")"), Some("]")),
        0x27 => ("0", Some("="), Some("}")),
        0x2d => ("+", Some("?"), None),
        0x2e => ("´", Some("`"), Some("|")),
        0x2f => ("Å", None, None),
        0x30 => ("¨", Some("^"), Some("~")),
        0x31 | 0x32 => ("'", Some("*"), None),
        0x33 => ("Æ", None, None),
        0x34 => ("Ø", None, None),
        0x64 => ("<", Some(">"), Some("\\")),
        0x36 => (",", Some(";"), None),
        0x37 => (".", Some(":"), None),
        0x38 => ("-", Some("_"), None),
        _ => return None,
    })
}

/// What's printed on this key's cap under `set` (port of printedLegend).
pub fn printed_legend(k: &PhysicalKey, set: LegendSet) -> Legend {
    if k.default_base.page == KeyPage::Keyboard {
        if let Some(l) = by_usage(set, k.default_base.usage_low) {
            return l;
        }
    }
    leg(k.label, k.sublabel, None)
}

pub fn printed_fixed_legend(k: &FixedKey, set: LegendSet) -> Legend {
    if let Some(l) = k.usage.and_then(|u| by_usage(set, u)) {
        return l;
    }
    leg(k.label, k.sublabel, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{layout, Variant};

    /// Positions whose legend differs between layouts (everything but letters).
    fn is_symbol_position(u: u8) -> bool {
        matches!(u, 0x1e..=0x27 | 0x2d..=0x38 | 0x64) && u != 0x31
    }

    #[test]
    fn every_set_covers_every_key_position() {
        for set in LegendSet::ALL {
            for v in [Variant::Iso, Variant::Ansi] {
                let l = layout(v);
                let mut seen = std::collections::HashMap::new();
                for k in &l.keys {
                    let g = printed_legend(k, set);
                    assert!(!g.label.is_empty(), "{set:?} {v:?} slot {}", k.slot);
                    let u = k.default_base.usage_low;
                    if k.default_base.page == KeyPage::Keyboard
                        && (matches!(u, 0x1e..=0x27 | 0x2d..=0x38 | 0x04..=0x1d))
                    {
                        // No two character keys print the same main legend.
                        if let Some(prev) = seen.insert(g.label.clone(), k.slot) {
                            panic!("{set:?} {v:?}: {} on slots {prev} and {}", g.label, k.slot);
                        }
                    }
                }
                for f in &l.fixed_keys {
                    assert!(!printed_fixed_legend(f, set).label.is_empty());
                }
            }
            if set != LegendSet::Us {
                for u in 0x1e..=0x64u8 {
                    if is_symbol_position(u) {
                        assert!(
                            by_usage(set, u).is_some() || set == LegendSet::Uk,
                            "{set:?} {u:#x}"
                        );
                    }
                }
                assert!(by_usage(set, 0x32).is_some() && by_usage(set, 0x31).is_some());
                assert!(by_usage(set, 0x64).is_some());
            }
        }
    }

    #[test]
    fn spot_checks() {
        let l = |s, u| by_usage(s, u).unwrap();
        assert_eq!(l(LegendSet::German, 0x1c).label, "Z");
        assert_eq!(l(LegendSet::French, 0x04).label, "Q");
        assert_eq!(l(LegendSet::French, 0x1e).sublabel.as_deref(), Some("1"));
        assert_eq!(l(LegendSet::Norwegian, 0x33).label, "Ø");
        assert_eq!(l(LegendSet::Danish, 0x33).label, "Æ");
        assert_eq!(l(LegendSet::Uk, 0x64).label, "\\");
        assert_eq!(
            by_usage(LegendSet::Finnish, 0x34),
            by_usage(LegendSet::Swedish, 0x34)
        );
        for s in LegendSet::ALL {
            assert_eq!(LegendSet::from_key(s.key()), Some(s));
        }
    }
}
