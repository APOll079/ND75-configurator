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
/// Most packets in one write, terminator included. The firmware stores packet
/// n at 0xA000 + 64n; a 49th would land on the Fn keymap page (0xAC00).
pub const MAX_PACKETS: usize = 48;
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
    /// Wait after this step in 10 ms ticks (the official recorder counts
    /// the same). 0 is sent as 10, like the official tool. One event holds at
    /// most 255 ticks; longer waits are split when encoding, see
    /// [`encoded_len`].
    pub delay: u16,
}

/// Most a single event can wait, in ticks (2.55 s).
pub const MAX_EVENT_DELAY: u16 = 255;

/// How many events a step takes once its delay is split.
pub fn step_events(s: &MacroStep) -> usize {
    1 + (s.delay.saturating_sub(MAX_EVENT_DELAY) as usize).div_ceil(MAX_EVENT_DELAY as usize)
}

/// Events a macro takes on the keyboard, long delays included. This is what
/// counts against [`MAX_STEPS`].
pub fn encoded_len(m: &[MacroStep]) -> usize {
    m.iter().map(step_events).sum()
}

/// The events one step becomes. A wait over 255 ticks goes first on the step
/// itself, the rest on repeats of the same event (a key already down gets
/// pressed again, a key already up released again), which should change
/// nothing. UNCONFIRMED on hardware: the official tool never writes more than
/// 255 ticks, so how the firmware treats these repeats isn't known.
fn split(s: &MacroStep) -> Vec<MacroStep> {
    let mut out = Vec::with_capacity(step_events(s));
    let mut left = s.delay;
    loop {
        let d = left.min(MAX_EVENT_DELAY);
        out.push(MacroStep { delay: d, ..*s });
        left -= d;
        if left == 0 {
            return out;
        }
    }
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
    /// Macro index; counts events after long delays are split.
    TooManySteps(usize),
    /// All macros together don't fit the keyboard's macro memory.
    TooMuchData,
}

impl std::fmt::Display for MacroError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MacroError::TooManyMacros => write!(f, "at most {MAX_MACROS} macros fit"),
            MacroError::TooManySteps(i) => {
                write!(f, "macro {} has more than {MAX_STEPS} steps", i + 1)
            }
            MacroError::TooMuchData => write!(f, "the macros don't fit; remove some steps"),
        }
    }
}

/// The packets for a macro write, terminator packet included.
pub fn encode_macros(macros: &[Vec<MacroStep>]) -> Result<Vec<Packet>, MacroError> {
    if macros.len() > MAX_MACROS {
        return Err(MacroError::TooManyMacros);
    }
    if let Some(i) = macros.iter().position(|m| encoded_len(m) > MAX_STEPS) {
        return Err(MacroError::TooManySteps(i));
    }
    let macros: Vec<Vec<MacroStep>> = macros
        .iter()
        .map(|m| m.iter().flat_map(split).collect())
        .collect();
    let data_len: usize = macros.iter().map(|m| 8 + 8 * m.len()).sum();
    let packets = (DATA_START + data_len).div_ceil(64).max(MIN_PACKETS);
    if packets + 1 > MAX_PACKETS {
        return Err(MacroError::TooMuchData);
    }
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
            bytes[at + 4] = if s.delay == 0 { 10 } else { s.delay as u8 };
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
    fn long_delay_is_split_over_repeats_of_the_step() {
        // 6 s = 600 ticks = 255 + 255 + 90.
        let m = vec![
            MacroStep {
                usage: 0x04,
                down: true,
                delay: 5,
            },
            MacroStep {
                usage: 0x04,
                down: false,
                delay: 600,
            },
        ];
        assert_eq!(encoded_len(&m), 4);
        let p = encode_macros(&[m]).unwrap();
        assert_eq!(p[6][16], 8); // 4 events * 2
        let ev = |i: usize| &p[6][24 + 8 * i..32 + 8 * i];
        assert_eq!(ev(0), &[0, 0, 4, 0xb0, 5, 0, 0, 0x50]);
        assert_eq!(ev(1), &[0, 0, 4, 0x30, 255, 0, 0, 0x50]);
        assert_eq!(ev(2), &[0, 0, 4, 0x30, 255, 0, 0, 0x50]);
        assert_eq!(ev(3), &[0, 0, 4, 0x30, 90, 0, 0, 0x50]);
    }

    #[test]
    fn long_delay_on_a_key_down_keeps_it_down() {
        let m = vec![MacroStep {
            usage: 0xe1,
            down: true,
            delay: 256,
        }];
        let p = encode_macros(&[m]).unwrap();
        assert_eq!(&p[6][24..32], &[0, 0, 0xe1, 0xb0, 255, 0, 0, 0x50]);
        assert_eq!(&p[6][32..40], &[0, 0, 0xe1, 0xb0, 1, 0, 0, 0x50]);
    }

    #[test]
    fn exactly_255_ticks_is_one_event() {
        let s = MacroStep {
            usage: 4,
            down: true,
            delay: 255,
        };
        assert_eq!(step_events(&s), 1);
        assert_eq!(step_events(&MacroStep { delay: 256, ..s }), 2);
        assert_eq!(step_events(&MacroStep { delay: 510, ..s }), 2);
        assert_eq!(step_events(&MacroStep { delay: 511, ..s }), 3);
    }

    #[test]
    fn split_events_count_against_the_step_limit() {
        // 59 plain steps plus one that needs 2 events = 61.
        let mut m = vec![tap(4)[0]; 59];
        m.push(MacroStep {
            usage: 4,
            down: false,
            delay: 300,
        });
        assert_eq!(encoded_len(&m), 61);
        assert_eq!(
            encode_macros(&[m.clone()]),
            Err(MacroError::TooManySteps(0))
        );
        m[0].delay = 1;
        m.pop();
        m.push(MacroStep {
            usage: 4,
            down: false,
            delay: 255,
        });
        assert_eq!(encoded_len(&m), 60);
        assert!(encode_macros(&[m]).is_ok());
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

    #[test]
    fn never_more_than_48_packets() {
        let full: Vec<MacroStep> = (0..MAX_STEPS)
            .map(|i| MacroStep {
                usage: 0x04,
                down: i % 2 == 0,
                delay: 1,
            })
            .collect();
        let mut list = Vec::new();
        loop {
            list.push(full.clone());
            match encode_macros(&list) {
                Ok(p) => assert!(p.len() <= MAX_PACKETS),
                Err(e) => {
                    assert_eq!(e, MacroError::TooMuchData);
                    break;
                }
            }
        }
    }
}
