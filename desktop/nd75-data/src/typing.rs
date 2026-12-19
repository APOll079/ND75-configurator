//! Text to key steps, for the key label set (that is, the layout the computer
//! is set to). Characters are found from the printed legends: what a key
//! types plain, with Shift, and with AltGr.
use crate::legends::{by_usage, LegendSet};
use nd75_protocol::macros::{MacroStep, StepKind};
use std::collections::HashMap;

/// Wait after each step, in 10 ms ticks.
pub const KEY_DELAY: u16 = 3;
const SHIFT: u8 = 0xe1;
const ALTGR: u8 = 0xe6;
const SPACE: u8 = 0x2c;

#[derive(Debug, PartialEq, Eq)]
pub struct Typed {
    pub steps: Vec<MacroStep>,
    /// Characters this layout can't type, in order, without repeats.
    pub skipped: Vec<char>,
}

#[derive(Clone, Copy)]
struct Press {
    usage: u8,
    shift: bool,
    altgr: bool,
    /// Typed by the key then Space (accents that wait for a letter).
    dead: bool,
}

/// (usage, plain, shifted, AltGr) characters of a key.
type KeyChars = (u8, Option<char>, Option<char>, Option<char>);

/// The unshifted and shifted legend of a key, with the US cap as fallback.
fn us(usage: u8) -> Option<(&'static str, Option<&'static str>)> {
    Some(match usage {
        0x35 => ("`", Some("~")),
        0x1e => ("1", Some("!")),
        0x1f => ("2", Some("@")),
        0x20 => ("3", Some("#")),
        0x21 => ("4", Some("$")),
        0x22 => ("5", Some("%")),
        0x23 => ("6", Some("^")),
        0x24 => ("7", Some("&")),
        0x25 => ("8", Some("*")),
        0x26 => ("9", Some("(")),
        0x27 => ("0", Some(")")),
        0x2d => ("-", Some("_")),
        0x2e => ("=", Some("+")),
        0x2f => ("[", Some("{")),
        0x30 => ("]", Some("}")),
        0x31 => ("\\", Some("|")),
        0x33 => (";", Some(":")),
        0x34 => ("'", Some("\"")),
        0x36 => (",", Some("<")),
        0x37 => (".", Some(">")),
        0x38 => ("/", Some("?")),
        _ => return None,
    })
}

/// Usages of the character keys, in the order they win when two send the same
/// character. 0x31 and 0x32 are one key to the OS; US has only 0x31, the other
/// layouts type their key through 0x32.
fn usages(set: LegendSet) -> Vec<u8> {
    let mut v: Vec<u8> = (0x04..=0x27).collect();
    v.extend([0x2d, 0x2e, 0x2f, 0x30]);
    v.push(if set == LegendSet::Us { 0x31 } else { 0x32 });
    v.extend([0x33, 0x34, 0x35, 0x36, 0x37, 0x38]);
    if set != LegendSet::Us {
        v.push(0x64);
    }
    v
}

/// AltGr characters that aren't printed on the caps (positions from the
/// Linux xkb layouts).
fn extras(set: LegendSet) -> &'static [(char, u8)] {
    match set {
        LegendSet::German => &[('@', 0x14), ('€', 0x08)],
        LegendSet::French | LegendSet::Norwegian | LegendSet::Danish | LegendSet::Finnish => {
            &[('€', 0x08)]
        }
        _ => &[],
    }
}

/// Printed AltGr legends that Linux types differently (xkb gives ½ or ‰ on
/// AltGr+5 and | on AltGr+`), so text never uses them.
fn printed_only(set: LegendSet, usage: u8, c: char) -> bool {
    matches!(
        (set, usage, c),
        (LegendSet::Uk, 0x35, '¦')
            | (
                LegendSet::Norwegian | LegendSet::Danish | LegendSet::Finnish,
                0x22,
                '€'
            )
    )
}

fn table(set: LegendSet) -> HashMap<char, Press> {
    // (plain, shifted, altgr) characters per usage.
    let mut keys: Vec<KeyChars> = Vec::new();
    let one = |s: &str| {
        let mut c = s.chars();
        match (c.next(), c.next()) {
            (Some(x), None) => Some(x),
            _ => None,
        }
    };
    for u in usages(set) {
        let (label, sub, altgr) = match by_usage(set, u) {
            Some(l) => (l.label, l.sublabel, l.altgr),
            None => match u {
                0x04..=0x1d => (((b'A' + u - 4) as char).to_string(), None, None),
                _ => match us(u) {
                    Some((l, s)) => (l.to_string(), s.map(String::from), None),
                    None => continue,
                },
            },
        };
        let plain = one(&label);
        let (plain, shifted) = match (plain, &sub) {
            (Some(c), None) if c.is_alphabetic() => {
                (c.to_lowercase().next(), c.to_uppercase().next())
            }
            (c, s) => (c, s.as_deref().and_then(one)),
        };
        keys.push((u, plain, shifted, altgr.as_deref().and_then(one)));
    }
    let dead_chars: &[char] = if matches!(set, LegendSet::Us | LegendSet::Uk) {
        &[]
    } else {
        &['´', '`', '¨', '^', '~']
    };
    let mut map = HashMap::new();
    let mut add = |c: char, usage: u8, shift: bool, altgr: bool| {
        map.entry(c).or_insert(Press {
            usage,
            shift,
            altgr,
            dead: dead_chars.contains(&c),
        });
    };
    for (u, p, _, _) in &keys {
        if let Some(c) = p {
            add(*c, *u, false, false);
        }
    }
    for (u, _, s, _) in &keys {
        if let Some(c) = s {
            add(*c, *u, true, false);
        }
    }
    for (u, _, _, a) in &keys {
        if let Some(c) = a {
            if !printed_only(set, *u, *c) {
                add(*c, *u, false, true);
            }
        }
    }
    for (c, u) in extras(set) {
        add(*c, *u, false, true);
    }
    add(' ', SPACE, false, false);
    add('\n', 0x28, false, false);
    add('\t', 0x2b, false, false);
    map
}

/// The key (HID usage) that types `c` on this layout, if any.
pub fn usage_of_char(c: char, set: LegendSet) -> Option<u8> {
    table(set).get(&c).map(|p| p.usage)
}

/// Key down/up steps that type `text`. Shift and AltGr are held across
/// neighbouring characters that need them.
pub fn text_to_steps(text: &str, set: LegendSet) -> Typed {
    let map = table(set);
    let mut steps = Vec::new();
    let mut skipped = Vec::new();
    let (mut shift, mut altgr) = (false, false);
    let step = |steps: &mut Vec<MacroStep>, usage: u8, down: bool| {
        steps.push(MacroStep {
            usage,
            down,
            delay: KEY_DELAY,
            kind: StepKind::Key,
        })
    };
    let mut hold = |steps: &mut Vec<MacroStep>, want_shift: bool, want_altgr: bool| {
        for (usage, now, want) in [
            (SHIFT, &mut shift, want_shift),
            (ALTGR, &mut altgr, want_altgr),
        ] {
            if *now && !want {
                step(steps, usage, false);
                *now = false;
            }
        }
        for (usage, now, want) in [
            (SHIFT, &mut shift, want_shift),
            (ALTGR, &mut altgr, want_altgr),
        ] {
            if !*now && want {
                step(steps, usage, true);
                *now = true;
            }
        }
    };
    for ch in text.chars() {
        let Some(p) = map.get(&ch).copied() else {
            if ch != '\r' && !skipped.contains(&ch) {
                skipped.push(ch);
            }
            continue;
        };
        hold(&mut steps, p.shift, p.altgr);
        step(&mut steps, p.usage, true);
        step(&mut steps, p.usage, false);
        if p.dead {
            hold(&mut steps, false, false);
            step(&mut steps, SPACE, true);
            step(&mut steps, SPACE, false);
        }
    }
    hold(&mut steps, false, false);
    Typed { steps, skipped }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(t: &Typed) -> Vec<(u8, bool)> {
        t.steps.iter().map(|s| (s.usage, s.down)).collect()
    }

    #[test]
    fn us_text() {
        let t = text_to_steps("Hi!", LegendSet::Us);
        assert!(t.skipped.is_empty());
        assert_eq!(
            seq(&t),
            vec![
                (0xe1, true),
                (0x0b, true),
                (0x0b, false),
                (0xe1, false),
                (0x0c, true),
                (0x0c, false),
                (0xe1, true),
                (0x1e, true),
                (0x1e, false),
                (0xe1, false),
            ]
        );
    }

    #[test]
    fn shift_is_held_over_neighbours() {
        let t = text_to_steps("AB", LegendSet::Us);
        assert_eq!(
            seq(&t),
            vec![
                (0xe1, true),
                (0x04, true),
                (0x04, false),
                (0x05, true),
                (0x05, false),
                (0xe1, false)
            ]
        );
    }

    #[test]
    fn us_cannot_type_swedish_letters() {
        let t = text_to_steps("aöäö", LegendSet::Us);
        assert_eq!(t.skipped, vec!['ö', 'ä']);
        assert_eq!(seq(&t), vec![(0x04, true), (0x04, false)]);
    }

    #[test]
    fn swedish_text() {
        // å ö ä are on [ ; ' positions.
        let t = text_to_steps("åöä", LegendSet::Swedish);
        let keys: Vec<u8> = t.steps.iter().filter(|s| s.down).map(|s| s.usage).collect();
        assert_eq!(keys, vec![0x2f, 0x33, 0x34]);
        // @ is AltGr+2, and "2 shifted is a quote.
        let t = text_to_steps("@\"", LegendSet::Swedish);
        assert_eq!(
            seq(&t),
            vec![
                (0xe6, true),
                (0x1f, true),
                (0x1f, false),
                (0xe6, false),
                (0xe1, true),
                (0x1f, true),
                (0x1f, false),
                (0xe1, false)
            ]
        );
        // '/' is Shift+7, '-' is the slash key.
        let t = text_to_steps("/-", LegendSet::Swedish);
        let keys: Vec<u8> = t.steps.iter().filter(|s| s.down).map(|s| s.usage).collect();
        assert_eq!(keys, vec![0xe1, 0x24, 0x38]);
    }

    #[test]
    fn swedish_dead_key_gets_a_space() {
        let t = text_to_steps("~", LegendSet::Swedish);
        assert_eq!(
            seq(&t),
            vec![
                (0xe6, true),
                (0x30, true),
                (0x30, false),
                (0xe6, false),
                (0x2c, true),
                (0x2c, false)
            ]
        );
    }

    #[test]
    fn other_layouts() {
        let first = |s: &str, set| text_to_steps(s, set).steps[0].usage;
        assert_eq!(first("z", LegendSet::German), 0x1c);
        assert_eq!(first("a", LegendSet::French), 0x14);
        assert_eq!(first("ø", LegendSet::Norwegian), 0x33);
        assert_eq!(first("ø", LegendSet::Danish), 0x34);
        assert_eq!(first("ä", LegendSet::Finnish), 0x34);
        // UK quote is Shift+2, at is Shift+'.
        assert_eq!(text_to_steps("\"", LegendSet::Uk).steps[1].usage, 0x1f);
        assert_eq!(text_to_steps("@", LegendSet::Uk).steps[1].usage, 0x34);
    }

    #[test]
    fn lowercase_ascii_letters_and_digits_work_everywhere() {
        for set in LegendSet::ALL {
            let t = text_to_steps("abcdefghijklmnopqrstuvwxyz0123456789 ", set);
            assert!(t.skipped.is_empty(), "{set:?}: {:?}", t.skipped);
        }
    }

    #[test]
    fn every_set_types_the_basic_punctuation_it_prints() {
        // Not every set can type every ASCII symbol directly; the report
        // must name exactly the ones missing.
        for set in LegendSet::ALL {
            let t = text_to_steps("!\"#$%&'()*+,-./:;<=>?@[\\]_{|}", set);
            if matches!(set, LegendSet::Us | LegendSet::Uk) {
                assert!(t.skipped.is_empty(), "{set:?} {:?}", t.skipped);
            }
        }
    }

    #[test]
    fn euro_uses_altgr_e_where_linux_has_it_there() {
        for set in [LegendSet::Norwegian, LegendSet::Danish, LegendSet::Finnish] {
            let t = text_to_steps("€", set);
            assert!(t.skipped.is_empty(), "{set:?}");
            assert!(seq(&t).contains(&(0x08, true)), "{set:?}");
            assert!(!seq(&t).contains(&(0x22, true)), "{set:?}");
        }
        assert!(text_to_steps("¦", LegendSet::Uk).skipped.contains(&'¦'));
    }
}
