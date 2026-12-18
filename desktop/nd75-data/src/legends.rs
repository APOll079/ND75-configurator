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
}
impl LegendSet {
    pub fn name(self) -> &'static str {
        match self {
            Self::Us => "US",
            Self::Swedish => "Swedish",
        }
    }
}

fn leg(label: &str, sublabel: Option<&str>, altgr: Option<&str>) -> Legend {
    Legend {
        label: label.into(),
        sublabel: sublabel.map(Into::into),
        altgr: altgr.map(Into::into),
    }
}

/// Override for a HID keyboard usage, if this set has one.
pub fn by_usage(set: LegendSet, usage: u8) -> Option<Legend> {
    if set == LegendSet::Us {
        return None;
    }
    // Swedish layout.
    let (l, s, a) = match usage {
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
        0x33 => ("Ö", None, None),
        0x34 => ("Ä", None, None),
        0x32 => ("'", Some("*"), None),
        0x64 => ("<", Some(">"), Some("|")),
        0x36 => (",", Some(";"), None),
        0x37 => (".", Some(":"), None),
        0x38 => ("-", Some("_"), None),
        _ => return None,
    };
    Some(leg(l, s, a))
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
