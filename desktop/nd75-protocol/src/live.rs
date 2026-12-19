//! Live per-LED stream (opcode 0x20). RAM only: the keyboard drops back to its
//! stored lighting about 5 s after the last frame.
//!
//! Frame: `04 20` with `[8]` = packet count, read the ACK, up to 8 packets of
//! 16 entries `[slot, R, G, B]`, then `04 02` and read the reply. Never write
//! config pages within 6 s of a frame, never send `04 F0` per frame.
//!
//! Nothing here talks to a keyboard; see `Nd75Device::live_frame`.
use crate::commands::PACKET_SIZE;
use crate::perkey::has_led;
use crate::{Error, Packet, Result};
use std::time::Duration;

/// Opcode of the live write.
pub const OP_LIVE: u8 = 0x20;
/// Entries per packet, packets per frame. Entry 0 of every packet is a zero
/// pad, as in the driver, so 15 LEDs fit in a packet.
pub const ENTRIES_PER_PACKET: usize = PACKET_SIZE / 4 - 1;
/// A frame that takes longer than this is abandoned.
pub const FRAME_BUDGET: Duration = Duration::from_millis(100);
pub const MAX_PACKETS: usize = 8;
/// Frames closer than this are skipped.
pub const MIN_GAP: Duration = Duration::from_millis(30);
/// The keyboard needs a frame at least this often to keep the colours.
pub const MAX_GAP: Duration = Duration::from_millis(100);
/// No frame for this long: the stream is treated as stopped.
pub const STALE: Duration = Duration::from_millis(1000);
/// No config write this soon after the last frame.
pub const CONFIG_GUARD: Duration = Duration::from_secs(6);

/// Packets for one frame: `(LED slot, RGB)` entries in order. Unused entries
/// of the last packet repeat the final entry, so they re-set the same LED to
/// the same colour. Only slots that have an LED are accepted.
pub fn encode_frame(leds: &[(usize, [u8; 3])]) -> Result<Vec<Packet>> {
    if leds.is_empty() {
        return Err(Error::Unexpected("empty live frame".into()));
    }
    if leds.len() > MAX_PACKETS * ENTRIES_PER_PACKET {
        return Err(Error::Unexpected("too many LEDs in one live frame".into()));
    }
    if let Some((s, _)) = leds.iter().find(|(s, _)| !has_led(*s)) {
        return Err(Error::Unexpected(format!("slot {s} has no LED")));
    }
    let last = *leds.last().unwrap();
    let n = leds.len().div_ceil(ENTRIES_PER_PACKET);
    Ok((0..n)
        .map(|p| {
            let mut pk = [0u8; PACKET_SIZE];
            for i in 0..ENTRIES_PER_PACKET {
                let (s, [r, g, b]) = leds
                    .get(p * ENTRIES_PER_PACKET + i)
                    .copied()
                    .unwrap_or(last);
                pk[(i + 1) * 4..(i + 1) * 4 + 4].copy_from_slice(&[s as u8, r, g, b]);
            }
            pk
        })
        .collect())
}

/// Entries of a frame's packets, padding included (the zero pad entry 0 of
/// each packet is skipped).
pub fn decode_frame(packets: &[Packet]) -> Vec<(u8, [u8; 3])> {
    packets
        .iter()
        .flat_map(|p| p.chunks(4).skip(1).map(|e| (e[0], [e[1], e[2], e[3]])))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_with_the_last_entry() {
        let p = encode_frame(&[(1, [1, 2, 3]), (2, [4, 5, 6])]).unwrap();
        assert_eq!(p.len(), 1);
        let d = decode_frame(&p);
        assert_eq!(d.len(), 15);
        assert_eq!(d[0], (1, [1, 2, 3]));
        assert!(d[1..].iter().all(|e| *e == (2, [4, 5, 6])));
    }

    #[test]
    fn rejects_bad_frames() {
        assert!(encode_frame(&[]).is_err());
        assert!(encode_frame(&[(0, [0; 3])]).is_err());
        assert!(encode_frame(&[(200, [0; 3])]).is_err());
        let all: Vec<_> = crate::perkey::LED_SLOTS
            .iter()
            .map(|&s| (s, [0; 3]))
            .collect();
        assert_eq!(encode_frame(&all).unwrap().len(), 6);
    }
}
