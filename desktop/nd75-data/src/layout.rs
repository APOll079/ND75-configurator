//! Port of `nd75-layout.ts` + `nd75-layout-iso.ts`. Units: 0.25u (1u = 4).
use crate::KeyBinding;

#[derive(Clone, Debug)]
pub struct PhysicalKey {
    /// page * 16 + page_number
    pub slot: usize,
    pub page: u8,
    pub page_number: u8,
    pub label: &'static str,
    pub sublabel: Option<&'static str>,
    pub fn_label: Option<&'static str>,
    pub row: u8,
    pub col: u16,
    pub width: u16,
    pub default_base: KeyBinding,
    /// ISO Enter: spans this row and the next; bottom part is ISO_ENTER_BOTTOM wide, right-aligned.
    pub iso_enter: bool,
}

/// Drawn but has no slot (ISO key left of Z).
#[derive(Clone, Debug)]
pub struct FixedKey {
    pub label: &'static str,
    pub sublabel: Option<&'static str>,
    pub row: u8,
    pub col: u16,
    pub width: u16,
    pub usage: Option<u8>,
    pub note: &'static str,
    /// Per-key LED slot (not a keymap slot), if the key has an LED.
    pub led: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Ansi,
    Iso,
}

#[derive(Clone, Copy, Debug)]
pub struct ScreenRect {
    pub col: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub struct LayoutDef {
    pub variant: Variant,
    pub name: &'static str,
    pub keys: Vec<PhysicalKey>,
    pub fixed_keys: Vec<FixedKey>,
    /// Extra space under row 0, in 0.25u.
    pub f_row_gap: u16,
    pub screen: ScreenRect,
    pub width: u16,
    pub height: u16,
}

pub const U: u16 = 4;
pub const ISO_ENTER_BOTTOM: u16 = 5;
/// The Fn key's slot (can't be remapped).
pub const FN_SLOT: usize = 6 * 16;

/// Y of a row's top edge in 0.25u, including the gap under row 0.
pub fn row_y(def: &LayoutDef, row: u8) -> u16 {
    row as u16 * U + if row > 0 { def.f_row_gap } else { 0 }
}

/// Row-building definition: (page, page_number, label, sublabel, fn_label, width, gap_before, hid usage).
struct Def {
    page: u8,
    pn: u8,
    label: &'static str,
    sub: Option<&'static str>,
    fn_label: Option<&'static str>,
    width: u16,
    gap: u16,
    usage: u8,
}

fn d(page: u8, pn: u8, label: &'static str, usage: u8) -> Def {
    Def {
        page,
        pn,
        label,
        sub: None,
        fn_label: None,
        width: U,
        gap: 0,
        usage,
    }
}
fn ds(page: u8, pn: u8, label: &'static str, sub: &'static str, usage: u8) -> Def {
    Def {
        sub: Some(sub),
        ..d(page, pn, label, usage)
    }
}
fn dw(page: u8, pn: u8, label: &'static str, width: u16, usage: u8) -> Def {
    Def {
        width,
        ..d(page, pn, label, usage)
    }
}
fn gap(mut x: Def, g: u16) -> Def {
    x.gap = g;
    x
}

fn layout_row(row: u8, defs: Vec<Def>, iso_enter: Option<(u8, u8)>) -> Vec<PhysicalKey> {
    let mut col = 0;
    defs.into_iter()
        .map(|x| {
            col += x.gap;
            let k = PhysicalKey {
                slot: x.page as usize * 16 + x.pn as usize,
                page: x.page,
                page_number: x.pn,
                label: x.label,
                sublabel: x.sub,
                fn_label: x.fn_label,
                row,
                col,
                width: x.width,
                default_base: KeyBinding::key(x.usage),
                iso_enter: iso_enter == Some((x.page, x.pn)),
            };
            col += x.width;
            k
        })
        .collect()
}

// Widths in 0.25u: 1.25u = 5, 1.5u = 6, 1.75u = 7, 2u = 8, 2.25u = 9, 6.25u = 25.
fn row0() -> Vec<PhysicalKey> {
    let mut esc = d(0, 1, "ESC", 0x29);
    esc.fn_label = Some("Reset");
    layout_row(
        0,
        vec![
            esc,
            gap(d(0, 2, "F1", 0x3a), 1),
            d(0, 3, "F2", 0x3b),
            d(0, 4, "F3", 0x3c),
            d(0, 5, "F4", 0x3d),
            gap(d(0, 6, "F5", 0x3e), 1),
            d(0, 7, "F6", 0x3f),
            d(0, 8, "F7", 0x40),
            d(0, 9, "F8", 0x41),
            gap(d(0, 10, "F9", 0x42), 1),
            d(0, 11, "F10", 0x43),
            d(0, 12, "F11", 0x44),
            d(0, 13, "F12", 0x45),
            // Printed order on the board is Ins then Del; DEL is 7.7, INS is 7.4.
            gap(d(7, 7, "DEL", 0x4c), 1),
            d(7, 4, "INS", 0x49),
        ],
        None,
    )
}

fn row1() -> Vec<PhysicalKey> {
    layout_row(
        1,
        vec![
            ds(1, 3, "`", "~", 0x35),
            ds(1, 4, "1", "!", 0x1e),
            ds(1, 5, "2", "@", 0x1f),
            ds(1, 6, "3", "#", 0x20),
            ds(1, 7, "4", "$", 0x21),
            ds(1, 8, "5", "%", 0x22),
            ds(1, 9, "6", "^", 0x23),
            ds(1, 10, "7", "&", 0x24),
            ds(1, 11, "8", "*", 0x25),
            ds(1, 12, "9", "(", 0x26),
            ds(1, 13, "0", ")", 0x27),
            ds(1, 14, "-", "_", 0x2d),
            ds(1, 15, "=", "+", 0x2e),
            dw(6, 7, "BACKSPACE", 2 * U, 0x2a),
            d(7, 6, "PGUP", 0x4b),
        ],
        None,
    )
}

/// Row 2 up to and including `]`.
fn row2_head() -> Vec<Def> {
    vec![
        dw(2, 5, "TAB", 6, 0x2b),
        d(2, 6, "Q", 0x14),
        d(2, 7, "W", 0x1a),
        d(2, 8, "E", 0x08),
        d(2, 9, "R", 0x15),
        d(2, 10, "T", 0x17),
        d(2, 11, "Y", 0x1c),
        d(2, 12, "U", 0x18),
        d(2, 13, "I", 0x0c),
        d(2, 14, "O", 0x12),
        d(2, 15, "P", 0x13),
        ds(3, 0, "[", "{", 0x2f),
        ds(3, 1, "]", "}", 0x30),
    ]
}

fn row2_ansi() -> Vec<PhysicalKey> {
    let mut defs = row2_head();
    let mut bs = ds(4, 3, "\\", "|", 0x31);
    bs.width = 6;
    defs.push(bs);
    defs.push(d(7, 9, "PGDN", 0x4e));
    layout_row(2, defs, None)
}

/// ISO: the top of ISO Enter (1.5u wide, slot 5.5) replaces the backslash.
fn row2_iso() -> Vec<PhysicalKey> {
    let mut defs = row2_head();
    defs.push(dw(5, 5, "ENTER", 6, 0x28));
    defs.push(d(7, 9, "PGDN", 0x4e));
    layout_row(2, defs, Some((5, 5)))
}

/// Row 3 up to and including `'`.
fn row3_head() -> Vec<Def> {
    vec![
        dw(3, 7, "CAPS", 7, 0x39),
        d(3, 8, "A", 0x04),
        d(3, 9, "S", 0x16),
        d(3, 10, "D", 0x07),
        d(3, 11, "F", 0x09),
        d(3, 12, "G", 0x0a),
        d(3, 13, "H", 0x0b),
        d(3, 14, "J", 0x0d),
        d(3, 15, "K", 0x0e),
        d(4, 0, "L", 0x0f),
        ds(4, 1, ";", ":", 0x33),
        ds(4, 2, "'", "\"", 0x34),
    ]
}

fn row3_ansi() -> Vec<PhysicalKey> {
    let mut defs = row3_head();
    defs.push(dw(5, 5, "ENTER", 9, 0x28));
    layout_row(3, defs, None)
}

fn row3_iso() -> Vec<PhysicalKey> {
    let mut defs = row3_head();
    // Non-US # (slot 6.11); the lower 1.25u of ISO Enter fills the rest of the row.
    defs.push(ds(6, 11, "#", "~", HID_NON_US_HASH));
    layout_row(3, defs, None)
}

fn row4_tail() -> Vec<Def> {
    vec![
        d(4, 10, "Z", 0x1d),
        d(4, 11, "X", 0x1b),
        d(4, 12, "C", 0x06),
        d(4, 13, "V", 0x19),
        d(4, 14, "B", 0x05),
        d(4, 15, "N", 0x11),
        d(5, 0, "M", 0x10),
        ds(5, 1, ",", "<", 0x36),
        ds(5, 2, ".", ">", 0x37),
        ds(5, 3, "/", "?", 0x38),
        dw(5, 4, "SHIFT", 7, 0xe5),
        d(6, 5, "\u{2191}", 0x52),
    ]
}

fn row4(iso: bool) -> Vec<PhysicalKey> {
    let mut defs = vec![dw(4, 9, "SHIFT", if iso { 5 } else { 9 }, 0xe1)];
    if iso {
        // Placeholder for the slotless FixedKey so columns advance.
        defs.push(d(255, 255, "", 0));
    }
    defs.extend(row4_tail());
    let mut keys = layout_row(4, defs, None);
    keys.retain(|k| k.page != 255);
    keys
}

fn row5() -> Vec<PhysicalKey> {
    layout_row(
        5,
        vec![
            dw(5, 11, "CTRL", 5, 0xe0),
            dw(5, 12, "WIN", 5, 0xe3),
            dw(5, 13, "ALT", 5, 0xe2),
            dw(5, 14, "SPACE", 25, 0x2c),
            dw(6, 0, "FN", 5, 0),
            dw(6, 2, "CTRL", 5, 0xe4),
            gap(d(6, 3, "\u{2190}", 0x50), 2),
            d(6, 4, "\u{2193}", 0x51),
            d(6, 6, "\u{2192}", 0x4f),
        ],
        None,
    )
}

/// HID usage for the ISO key next to Enter (Keyboard Non-US # and ~).
pub const HID_NON_US_HASH: u8 = 0x32;
/// HID usage for the ISO key left of Z (Keyboard Non-US \ and |, KEY_102ND).
pub const HID_NON_US_BACKSLASH: u8 = 0x64;
/// Slot of the ISO key between ' and Enter (page 6, pageNumber 11).
pub const ISO_HASH_SLOT: usize = 6 * 16 + 11;
/// Per-key slot of the ISO `<` key's LED (LED 85, between Left Shift and Z).
pub const ISO_LESS_LED: usize = 7 * 16 - 1;
/// Slot of the ANSI backslash (page 4, pageNumber 3), absent on ISO.
pub const ANSI_BACKSLASH_SLOT: usize = 4 * 16 + 3;

pub fn layout(v: Variant) -> LayoutDef {
    let iso = v == Variant::Iso;
    let mut keys = row0();
    keys.extend(row1());
    keys.extend(if iso { row2_iso() } else { row2_ansi() });
    keys.extend(if iso { row3_iso() } else { row3_ansi() });
    keys.extend(row4(iso));
    keys.extend(row5());
    let fixed_keys = if iso {
        vec![FixedKey {
            label: "<",
            sublabel: Some(">"),
            row: 4,
            col: 5,
            width: U,
            usage: Some(HID_NON_US_BACKSLASH),
            note: "This key can't be changed, because Chilkey sold an ISO keyboard and built \
                   software with no entry for its ISO key. Total garbage, Chilkey.",
            led: Some(ISO_LESS_LED),
        }]
    } else {
        Vec::new()
    };
    let f_row_gap = 1;
    LayoutDef {
        variant: v,
        name: if iso { "ISO" } else { "ANSI" },
        keys,
        fixed_keys,
        f_row_gap,
        // 3 rows + gap + 1.5 (0.25u units), measured from the photo.
        screen: ScreenRect {
            col: 60.5,
            y: (3 * U + f_row_gap) as f32 + 1.5,
            width: 3.0,
            height: 5.0,
        },
        width: 64,
        height: 25,
    }
}
