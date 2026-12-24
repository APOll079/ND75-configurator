//! The key switches and their fifteen columns by six rows.
//!
//! The firmware drives one column pin high and reads six row pins (0x388E).
//! Positions are column * 8 + row. Assumed: a diode per switch, so no ghosting
//! (the keyboard reports any number of keys at once).

use crate::board::HZ;

const P0: u32 = 0x4004_4000;
const P2: u32 = 0x4004_8000;
/// The column pins: port and bit (the switch at 0x379E).
pub(crate) const COLUMNS: [(u32, u32); 15] = [
    (P0, 4),
    (P0, 5),
    (P2, 0),
    (P2, 1),
    (P2, 2),
    (P2, 3),
    (P0, 6),
    (P0, 7),
    (P2, 4),
    (P2, 5),
    (P2, 6),
    (P2, 7),
    (P2, 14),
    (P2, 8),
    (P2, 9),
];

/// Assumed: while bouncing, the contact may change every 100 us.
const BOUNCE_STEP: u64 = HZ / 10_000;
/// Assumed: a worn switch that chatters is open for a quarter of the 4 ms
/// stretches it is held.
const CHATTER_STEP: u64 = HZ / 250;

#[derive(Default)]
pub struct Matrix {
    /// Keys held down by a finger.
    pressed: Vec<u8>,
    stuck: Vec<u8>,
    chatter: Vec<u8>,
    /// How long a contact bounces after it closes or opens, in cycles.
    bounce: u64,
    seed: u64,
    /// Contacts still bouncing: position and since when.
    edges: Vec<(u8, u64)>,
}

/// A well mixed number from three (splitmix64).
fn mix(a: u64, b: u64, c: u64) -> u64 {
    let mut z = a
        .wrapping_add(b.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(c.wrapping_mul(0xD1B5_4A32_D192_ED03));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn set(list: &mut Vec<u8>, p: u8, on: bool) {
    list.retain(|q| *q != p);
    if on {
        list.push(p);
    }
}

impl Matrix {
    fn down(&self, p: u8) -> bool {
        self.pressed.contains(&p) || self.stuck.contains(&p)
    }

    fn change(&mut self, p: u8, now: u64, f: impl FnOnce(&mut Self)) {
        let was = self.down(p);
        f(self);
        if self.bounce > 0 && was != self.down(p) {
            let bounce = self.bounce;
            self.edges.retain(|e| e.0 != p && now - e.1 < bounce);
            self.edges.push((p, now));
        }
    }

    pub(crate) fn key(&mut self, p: u8, down: bool, now: u64) {
        self.change(p, now, |m| set(&mut m.pressed, p, down));
    }

    pub(crate) fn stick(&mut self, p: u8, on: bool, now: u64) {
        self.change(p, now, |m| set(&mut m.stuck, p, on));
    }

    pub(crate) fn chatter(&mut self, p: u8, on: bool) {
        set(&mut self.chatter, p, on);
    }

    pub(crate) fn set_bounce(&mut self, cycles: u64, seed: u64) {
        (self.bounce, self.seed) = (cycles, seed);
        self.edges.clear();
    }

    /// Lets every finger go.
    pub(crate) fn release_all(&mut self) {
        self.pressed.clear();
        self.edges.clear();
    }

    /// After a restart, when time begins again.
    pub(crate) fn restart(&mut self) {
        self.edges.clear();
    }

    /// Whether the contact at `p` is closed at this cycle.
    fn closed(&self, p: u8, now: u64) -> bool {
        if let Some(&(_, since)) = self.edges.iter().find(|e| e.0 == p) {
            let step = (now - since) / BOUNCE_STEP;
            // The first touch counts; then it is anyone's guess until it settles.
            if now - since < self.bounce && step > 0 {
                return mix(self.seed, since ^ u64::from(p) << 56, step) & 1 != 0;
            }
        }
        if !self.down(p) {
            return false;
        }
        !self.chatter.contains(&p) || mix(self.seed, u64::from(p), now / CHATTER_STEP) & 3 != 0
    }

    /// The rows that read high, bit 0 to 5, with these columns driven.
    pub(crate) fn rows(&self, now: u64, driven: impl Fn(u32, u32) -> bool) -> u8 {
        let mut rows = 0;
        // Only these can be closed: held, stuck or still bouncing.
        let all = self.pressed.iter().chain(&self.stuck);
        for &p in all.chain(self.edges.iter().map(|e| &e.0)) {
            let (port, bit) = COLUMNS[usize::from(p / 8)];
            if driven(port, bit) && self.closed(p, now) {
                rows |= 1 << (p % 8);
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_bounces_and_then_settles() {
        let mut m = Matrix::default();
        let ms = HZ / 1000;
        m.set_bounce(5 * ms, 1);
        m.key(8, true, 1000);
        let seen: Vec<bool> = (0..50)
            .map(|i| m.closed(8, 1000 + i * BOUNCE_STEP))
            .collect();
        assert!(seen[0] && seen.contains(&false), "{seen:?}");
        assert!(m.closed(8, 1000 + 5 * ms));
        m.key(8, false, 100 * ms);
        assert!((1..50).any(|i| m.closed(8, 100 * ms + i * BOUNCE_STEP)));
        assert!(!m.closed(8, 106 * ms));
    }

    #[test]
    fn a_row_reads_high_only_under_its_column() {
        let mut m = Matrix::default();
        m.key(8 + 3, true, 0);
        assert_eq!(m.rows(0, |p, b| (p, b) == COLUMNS[1]), 1 << 3);
        assert_eq!(m.rows(0, |p, b| (p, b) == COLUMNS[2]), 0);
        m.stick(16, true, 0);
        m.release_all();
        assert_eq!(m.rows(0, |_, _| true), 1);
    }
}
