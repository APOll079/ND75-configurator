//! Port of `keymap.ts`. A layer is 9 packets; slot = page * 16 + pageNumber.
//!
//! Wire entry (4 bytes):
//! * keyboard `[0x02, modifier, usage, 0]`
//! * consumer and system `[0x03, low, high, 0]`
//! * mouse `[0x01, 0x01, button, 0]`
//! * experimental three-tap `[0x07, usage1, usage2, usage3]` (untested on hardware)
//! * unbound `[0, 0, 0, 0]`
use crate::commands::{KEYMAP_PACKET_COUNT, KEY_ENTRY_SIZE, MAX_KEY_SLOTS, PACKET_SIZE};
use crate::packet::{apply_terminator, empty_packet};
use crate::{KeyBinding, KeyPage, Packet};

pub type Layer9 = [Packet; 9];

const KEYS_PER_PACKET: usize = PACKET_SIZE / KEY_ENTRY_SIZE;

/// Exchange the entries of the ISO `<` and `#` keys between the V1.01
/// numbering (slots 108 and 107) and V1.03's (111 and 110). It swaps, so
/// applying it twice gives the original, and the other slots are untouched.
pub fn swap_iso_keys(l: &mut Layer9) {
    for (a, b) in [(108usize, 111usize), (107, 110)] {
        let (pa, oa) = (a / KEYS_PER_PACKET, (a % KEYS_PER_PACKET) * KEY_ENTRY_SIZE);
        let (pb, ob) = (b / KEYS_PER_PACKET, (b % KEYS_PER_PACKET) * KEY_ENTRY_SIZE);
        for i in 0..KEY_ENTRY_SIZE {
            let t = l[pa][oa + i];
            l[pa][oa + i] = l[pb][ob + i];
            l[pb][ob + i] = t;
        }
    }
}

/// Wire bytes for one binding, e.g. Ctrl+C -> [2, 1, 6, 0].
pub fn encode_binding(b: &KeyBinding) -> [u8; 4] {
    if b.page != KeyPage::Macro && b.usage_low == 0 && b.usage_high == 0 && b.modifiers == 0 {
        return [0, 0, 0, 0];
    }
    match b.page {
        KeyPage::Keyboard => [0x02, b.modifiers, b.usage_low, 0],
        KeyPage::Consumer | KeyPage::System => [0x03, b.usage_low, b.usage_high, 0],
        KeyPage::Mouse if b.usage_high == crate::keycodes::MOUSE_WHEEL => {
            [0x01, crate::keycodes::MOUSE_WHEEL, b.usage_low, 0]
        }
        KeyPage::Mouse => [0x01, 0x01, b.usage_low, 0],
        KeyPage::Macro => [0x06, b.usage_low, b.usage_high, b.modifiers],
        KeyPage::TapSequence => [0x07, b.usage_low, b.usage_high, b.modifiers],
    }
}

/// Decode 4 wire bytes (zeros = unbound / firmware default).
pub fn decode_binding(bytes: [u8; 4]) -> KeyBinding {
    let [b0, b1, b2, b3] = bytes;
    if b0 == 0 && b1 == 0 && b2 == 0 {
        return KeyBinding::unbound();
    }
    match b0 {
        0x06 => KeyBinding {
            page: KeyPage::Macro,
            usage_low: b1,
            usage_high: b2,
            modifiers: b3,
        },
        0x07 => KeyBinding {
            page: KeyPage::TapSequence,
            usage_low: b1,
            usage_high: b2,
            modifiers: b3,
        },
        0x02 => KeyBinding {
            page: KeyPage::Keyboard,
            usage_low: b2,
            usage_high: 0,
            modifiers: b1,
        },
        0x03 => KeyBinding {
            page: KeyPage::Consumer,
            usage_low: b1,
            usage_high: b2,
            modifiers: 0,
        },
        0x01 => KeyBinding {
            page: KeyPage::Mouse,
            usage_low: b2,
            usage_high: if b1 == crate::keycodes::MOUSE_WHEEL {
                crate::keycodes::MOUSE_WHEEL
            } else {
                0
            },
            modifiers: 0,
        },
        _ => KeyBinding::unbound(),
    }
}

/// All 144 slots.
pub fn decode_keymap(packets: &Layer9) -> Vec<KeyBinding> {
    let mut out = Vec::with_capacity(MAX_KEY_SLOTS);
    for packet in packets {
        for s in 0..KEYS_PER_PACKET {
            let o = s * KEY_ENTRY_SIZE;
            out.push(decode_binding([
                packet[o],
                packet[o + 1],
                packet[o + 2],
                packet[o + 3],
            ]));
        }
    }
    out
}

/// Encode up to 144 bindings; the last packet gets the 0xAA 0x55 terminator.
///
/// Panics (the TS throws) if there are more than 144 entries: "at most 144".
pub fn encode_keymap(keymap: &[KeyBinding]) -> Layer9 {
    assert!(
        keymap.len() <= MAX_KEY_SLOTS,
        "Keymap has {} entries but the ND75 supports at most {}.",
        keymap.len(),
        MAX_KEY_SLOTS
    );
    let mut packets: Layer9 = std::array::from_fn(|_| empty_packet());
    for (slot, b) in keymap.iter().enumerate() {
        let o = (slot % KEYS_PER_PACKET) * KEY_ENTRY_SIZE;
        packets[slot / KEYS_PER_PACKET][o..o + 4].copy_from_slice(&encode_binding(b));
    }
    apply_terminator(&mut packets[KEYMAP_PACKET_COUNT - 1]);
    packets
}

/// 144 unbound bindings.
pub fn blank_keymap() -> Vec<KeyBinding> {
    vec![KeyBinding::unbound(); MAX_KEY_SLOTS]
}

fn slot_position(slot: usize) -> (usize, usize) {
    assert!(
        slot < MAX_KEY_SLOTS,
        "Slot {slot} is outside 0-{}.",
        MAX_KEY_SLOTS - 1
    );
    (
        slot / KEYS_PER_PACKET,
        (slot % KEYS_PER_PACKET) * KEY_ENTRY_SIZE,
    )
}

/// The four raw bytes of one slot. Panics if `slot >= 144`.
pub fn read_slot_bytes(packets: &Layer9, slot: usize) -> [u8; 4] {
    let (p, o) = slot_position(slot);
    [
        packets[p][o],
        packets[p][o + 1],
        packets[p][o + 2],
        packets[p][o + 3],
    ]
}

/// A freshly erased board (after a firmware update) answers a keymap read
/// with all zeros, terminator included: every key then uses the firmware
/// default. Give such a layer its `AA 55` terminator so it can be patched and
/// written like any other. A layer with any content is left alone.
pub fn complete_blank_layer(l: &mut Layer9) {
    if l.iter().all(|p| p.iter().all(|b| *b == 0)) {
        let last = &mut l[KEYMAP_PACKET_COUNT - 1];
        last[PACKET_SIZE - 2] = 0xaa;
        last[PACKET_SIZE - 1] = 0x55;
    }
}

/// A layer with every key on the firmware's own default, as on a new board.
/// What a damaged layer is replaced with.
pub fn stock_layer() -> Layer9 {
    let mut l = [[0; PACKET_SIZE]; KEYMAP_PACKET_COUNT];
    apply_terminator(&mut l[KEYMAP_PACKET_COUNT - 1]);
    l
}

/// Empty when the layer looks sane enough to patch and write back.
pub fn raw_layer_problems(packets: &[Packet]) -> Vec<String> {
    let mut problems = Vec::new();
    if packets.len() != KEYMAP_PACKET_COUNT {
        problems.push(format!(
            "expected {} packets, got {}",
            KEYMAP_PACKET_COUNT,
            packets.len()
        ));
        return problems;
    }
    let last = &packets[KEYMAP_PACKET_COUNT - 1];
    if last[PACKET_SIZE - 2] != 0xaa || last[PACKET_SIZE - 1] != 0x55 {
        problems.push("the last packet has no 0xAA 0x55 terminator".to_string());
    }
    // Erased flash that was never filled in again (power lost in a write).
    // No key is stored with a first byte of 0xFF.
    let erased = packets
        .iter()
        .flat_map(|p| p.chunks(KEY_ENTRY_SIZE))
        .filter(|e| e[0] == 0xff)
        .count();
    if erased > 0 {
        problems.push(format!("{erased} keys are erased"));
    }
    problems
}

/// Copy of `packets` with only `slot` changed. Keeps every other byte.
///
/// Panics for slot 143 ("The last slot holds the terminator.") and for slots
/// past it ("Slot N is outside 0-143.").
pub fn patch_slot(packets: &Layer9, slot: usize, bytes: [u8; 4]) -> Layer9 {
    assert!(
        slot != MAX_KEY_SLOTS - 1,
        "The last slot holds the terminator."
    );
    let (p, o) = slot_position(slot);
    let mut copy = *packets;
    copy[p][o..o + 4].copy_from_slice(&bytes);
    copy
}

/// Slots whose bytes differ between two raw layers.
pub fn changed_slots(a: &Layer9, b: &Layer9) -> Vec<usize> {
    (0..MAX_KEY_SLOTS)
        .filter(|&s| read_slot_bytes(a, s) != read_slot_bytes(b, s))
        .collect()
}
