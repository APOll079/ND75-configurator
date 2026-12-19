//! The per-key colour page (`04 22` read, `04 23` write): 9 packets, 144 slots
//! of `[slot, R, G, B]`. A slot whose first byte is not its own number is
//! ignored by the keyboard (dark). Slot numbers are the keymap's.
use crate::commands::{KEYMAP_PACKET_COUNT, MAX_KEY_SLOTS, PACKET_SIZE};
use crate::keymap::Layer9;
use crate::packet::{apply_terminator, empty_packet};

const ENTRY: usize = 4;
const PER_PACKET: usize = PACKET_SIZE / ENTRY;

/// Slots that have an LED (firmware ROM table at 0x1511c; every other slot is
/// "no LED", value 108).
pub const LED_SLOTS: [usize; 83] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
    37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65,
    66, 67, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 91, 92, 93, 94, 95, 96, 98, 99,
    100, 101, 102, 103, 110, 111, 116, 118, 119, 121,
];

pub fn has_led(slot: usize) -> bool {
    LED_SLOTS.contains(&slot)
}

/// The ISO "#" key has slot 107, which has no LED entry. Its LED is 75, which
/// the firmware's table lists at slot 110 (matrix, LED and keymap tables
/// agree; static analysis, like the `<` key's slot 111 which hardware
/// confirmed). Slot 67 is the ANSI `\` key's LED, not used by an ISO key.
const ISO_HASH_SLOT: usize = 107;
const ISO_HASH_LED: usize = 110;
/// The ISO `<` key (left of Z) has keymap slot 108, also without an LED
/// entry; its LED is the table's slot 111 (hardware confirmed).
const ISO_LESS_SLOT: usize = 108;
const ISO_LESS_LED: usize = 111;

/// The per-key page slot that lights the key with keymap slot `slot`.
pub fn led_slot(slot: usize) -> Option<usize> {
    if has_led(slot) {
        Some(slot)
    } else if slot == ISO_HASH_SLOT {
        Some(ISO_HASH_LED)
    } else if slot == ISO_LESS_SLOT {
        Some(ISO_LESS_LED)
    } else {
        None
    }
}

/// One colour per slot; `None` = ignored by the keyboard (dark).
pub type PerKey = Vec<Option<[u8; 3]>>;

fn pos(slot: usize) -> (usize, usize) {
    assert!(slot < MAX_KEY_SLOTS, "Slot {slot} is outside 0-143.");
    (slot / PER_PACKET, (slot % PER_PACKET) * ENTRY)
}

/// The colour of every slot (144 entries). A slot counts when its first byte
/// equals its number.
pub fn decode_perkey(packets: &Layer9) -> PerKey {
    (0..MAX_KEY_SLOTS)
        .map(|s| {
            let (p, o) = pos(s);
            let e = &packets[p][o..o + ENTRY];
            (e[0] as usize == s).then_some([e[1], e[2], e[3]])
        })
        .collect()
}

/// `base` with only the listed slots changed (`None` clears a slot). Every other
/// byte is kept. The page ends in AA 55 like the other pages.
pub fn patch_perkey(base: &Layer9, changes: &[(usize, Option<[u8; 3]>)]) -> Layer9 {
    let mut out = *base;
    for &(slot, colour) in changes {
        let (p, o) = pos(slot);
        out[p][o..o + ENTRY].copy_from_slice(&match colour {
            Some([r, g, b]) => [slot as u8, r, g, b],
            None => [0; 4],
        });
    }
    apply_terminator(&mut out[KEYMAP_PACKET_COUNT - 1]);
    out
}

/// A page with nothing lit.
pub fn blank_perkey() -> Layer9 {
    std::array::from_fn(|_| empty_packet())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_bytes_carry_the_slot_number() {
        let p = patch_perkey(
            &blank_perkey(),
            &[(1, Some([1, 2, 3])), (20, Some([9, 8, 7]))],
        );
        assert_eq!(&p[0][4..8], &[1, 1, 2, 3]);
        assert_eq!(&p[1][16..20], &[20, 9, 8, 7]);
        let d = decode_perkey(&p);
        assert_eq!(d[1], Some([1, 2, 3]));
        assert_eq!(d[20], Some([9, 8, 7]));
        assert_eq!(d[2], None);
        assert_eq!((p[8][62], p[8][63]), (0xaa, 0x55));
    }

    #[test]
    fn wrong_slot_byte_is_ignored_and_clearing_zeroes_the_entry() {
        let mut p = blank_perkey();
        p[0][8..12].copy_from_slice(&[7, 1, 1, 1]); // slot 2 holds "7": not its number
        assert_eq!(decode_perkey(&p)[2], None);
        let q = patch_perkey(&patch_perkey(&p, &[(3, Some([5, 5, 5]))]), &[(3, None)]);
        assert_eq!(&q[0][12..16], &[0; 4]);
        // Untouched bytes survive.
        assert_eq!(&q[0][8..12], &[7, 1, 1, 1]);
    }

    #[test]
    fn erased_page_decodes_to_nothing() {
        let p: Layer9 = [[0xff; 64]; 9];
        assert!(decode_perkey(&p).iter().all(|c| c.is_none()));
    }

    #[test]
    fn led_table_has_83_unique_slots() {
        let mut v = LED_SLOTS.to_vec();
        v.dedup();
        assert_eq!(v.len(), 83);
        assert!(v.windows(2).all(|w| w[0] < w[1]) && v[82] < 143);
    }
}
