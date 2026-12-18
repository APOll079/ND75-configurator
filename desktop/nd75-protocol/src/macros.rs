//! Macros, as the official configurator writes them (its `set0415`).
//!
//! All macros go in one write that replaces whatever the keyboard had.
//! The keyboard can't be asked for its macros, so the app keeps its own copy.
//!
//! Layout of the bytes sent (64-byte packets, at least 7, then one packet
//! that is all zeros except AA 55 at 62-63):
//!
//! * bytes 0..400: one 4-byte entry per macro, `[offset lo, offset hi, 0, 0]`,
//!   the offset of that macro's data counted from byte 0.
//! * from byte 400, each macro: an 8-byte header `[steps * 2, 0, 0, 0, 0, 0, 0, 0]`,
//!   then 8 bytes per step `[0, 0, usage, 0xB0 down / 0x30 up, delay, 0, 0, 0x50]`.
//!
//! A key bound to a macro sends `[6, macro number, run mode, count]`.
use crate::Packet;

/// Where macro data starts, after the offset table.
const DATA_START: usize = 400;
const MIN_PACKETS: usize = 7;
/// The official recorder stops at 60 steps.
pub const MAX_STEPS: usize = 60;
/// Room in the offset table.
pub const MAX_MACROS: usize = DATA_START / 4;

const DOWN: u8 = 0xb0;
const UP: u8 = 0x30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroStep {
    /// HID keyboard usage (modifiers as 0xE0..=0xE7).
    pub usage: u8,
    pub down: bool,
    /// Wait after this step, in the keyboard's units (the official recorder
    /// counts 10 ms ticks). 0 is sent as 10, like the official tool.
    pub delay: u8,
}

/// How a macro key plays, the third byte of `[6, number, mode, count]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunMode {
    PlayOnce = 0,
    /// Play `count` times (1..=255).
    PlayTimes = 1,
    StopOnNextPress = 2,
    ReleaseToStop = 3,
    ClickToPlay = 4,
}

impl RunMode {
    pub const ALL: [RunMode; 5] = [
        RunMode::PlayOnce,
        RunMode::PlayTimes,
        RunMode::StopOnNextPress,
        RunMode::ReleaseToStop,
        RunMode::ClickToPlay,
    ];

    /// The official configurator's names.
    pub fn name(self) -> &'static str {
        match self {
            RunMode::PlayOnce => "Play once",
            RunMode::PlayTimes => "Play multiple times",
            RunMode::StopOnNextPress => "Stop when key pressed again",
            RunMode::ReleaseToStop => "Release to stop",
            RunMode::ClickToPlay => "Click to play",
        }
    }

    pub fn from_byte(b: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|m| *m as u8 == b)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum MacroError {
    TooManyMacros,
    TooManySteps(usize),
}

impl std::fmt::Display for MacroError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MacroError::TooManyMacros => write!(f, "at most {MAX_MACROS} macros fit"),
            MacroError::TooManySteps(i) => {
                write!(f, "macro {} has more than {MAX_STEPS} steps", i + 1)
            }
        }
    }
}

/// The packets for a macro write, terminator packet included.
pub fn encode_macros(macros: &[Vec<MacroStep>]) -> Result<Vec<Packet>, MacroError> {
    if macros.len() > MAX_MACROS {
        return Err(MacroError::TooManyMacros);
    }
    if let Some(i) = macros.iter().position(|m| m.len() > MAX_STEPS) {
        return Err(MacroError::TooManySteps(i));
    }
    let data_len: usize = macros.iter().map(|m| 8 + 8 * m.len()).sum();
    let packets = (DATA_START + data_len).div_ceil(64).max(MIN_PACKETS);
    let mut bytes = vec![0u8; packets * 64];

    let mut offset = DATA_START;
    for (i, m) in macros.iter().enumerate() {
        bytes[i * 4] = (offset % 256) as u8;
        bytes[i * 4 + 1] = (offset / 256) as u8;
        bytes[offset] = (m.len() * 2) as u8;
        let mut at = offset + 8;
        for s in m {
            bytes[at + 2] = s.usage;
            bytes[at + 3] = if s.down { DOWN } else { UP };
            bytes[at + 4] = if s.delay == 0 { 10 } else { s.delay };
            bytes[at + 7] = 0x50;
            at += 8;
        }
        offset = at;
    }

    let mut out: Vec<Packet> = bytes
        .chunks(64)
        .map(|c| {
            let mut p = [0u8; 64];
            p.copy_from_slice(c);
            p
        })
        .collect();
    let mut end = [0u8; 64];
    end[62] = 0xaa;
    end[63] = 0x55;
    out.push(end);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(usage: u8) -> [MacroStep; 2] {
        [
            MacroStep {
                usage,
                down: true,
                delay: 5,
            },
            MacroStep {
                usage,
                down: false,
                delay: 0,
            },
        ]
    }

    #[test]
    fn one_small_macro_fits_the_minimum() {
        let p = encode_macros(&[tap(0x04).to_vec()]).unwrap();
        assert_eq!(p.len(), MIN_PACKETS + 1);
        // Offset table: 400 = 0x190.
        assert_eq!(&p[0][..4], &[0x90, 0x01, 0, 0]);
        // Data at 400 = packet 6, byte 16.
        assert_eq!(&p[6][16..24], &[4, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&p[6][24..32], &[0, 0, 0x04, 0xb0, 5, 0, 0, 0x50]);
        assert_eq!(&p[6][32..40], &[0, 0, 0x04, 0x30, 10, 0, 0, 0x50]);
        let end = p.last().unwrap();
        assert_eq!((end[62], end[63]), (0xaa, 0x55));
        assert!(end[..62].iter().all(|b| *b == 0));
    }

    #[test]
    fn second_macro_offset_follows_the_first() {
        let a = tap(0x04).to_vec();
        let b = tap(0x05).to_vec();
        let p = encode_macros(&[a, b]).unwrap();
        // 400 + 8 + 2 * 8 = 424 = 0x1A8.
        assert_eq!(&p[0][4..8], &[0xa8, 0x01, 0, 0]);
        assert_eq!(p[6][40], 4);
        assert_eq!(p[6][48 + 2], 0x05);
    }

    #[test]
    fn same_packet_count_as_the_official_tool() {
        // Official: 7 packets while macros*2 + steps*2 <= 12, then
        // 7 + ceil((that - 12) / 16).
        for (macros, steps) in [(1, 4), (1, 5), (1, 20), (3, 60), (10, 7)] {
            let list = vec![vec![tap(4)[0]; steps]; macros];
            let ie = macros * 2 + macros * steps * 2;
            let want = if ie < 12 {
                7
            } else {
                7 + (ie - 12).div_ceil(16)
            };
            assert_eq!(
                encode_macros(&list).unwrap().len(),
                want + 1,
                "{macros} x {steps}"
            );
        }
    }

    #[test]
    fn limits() {
        assert_eq!(
            encode_macros(&[vec![tap(4)[0]; MAX_STEPS + 1]]),
            Err(MacroError::TooManySteps(0))
        );
        assert!(encode_macros(&vec![vec![]; MAX_MACROS + 1]).is_err());
        assert_eq!(encode_macros(&[]).unwrap().len(), MIN_PACKETS + 1);
    }
}
