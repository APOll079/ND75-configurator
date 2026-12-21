//! Macros, as the official configurator writes them (its `set0415`).
//!
//! All macros go in one write that replaces whatever the keyboard had.
//! They can be read back with 0x14 ([`decode_macros`]); names aren't stored.
//!
//! Layout of the bytes sent (64-byte packets, at least 7, then one packet
//! that is all zeros except AA 55 at 62-63):
//!
//! * bytes 0..400: one 4-byte entry per macro, `[offset lo, offset hi, 0, 0]`,
//!   the offset of that macro's data counted from byte 0.
//! * from byte 400, each macro: an 8-byte header `[events * 2` as 16 bits
//!   little endian`, 0, 0, 0, 0, 0, 0]`, then 8 bytes per event
//!   `[0, 0, value, type, delay b0, delay b1, delay b2, 0x50]`. Type 0xB0 / 0x30
//!   is a key down / up, 0x90 / 0x10 a mouse button down / up (value = button
//!   mask), 0x20 a wheel step (value 0xFF up, 1 down, as in keymap mouse
//!   entries; sent by the next mouse event, so a second 0x20 event with value 0
//!   follows to clear it, or the next click would carry the wheel too).
//!   The delay is **milliseconds** (28 bits; the firmware counts a 1 ms tick,
//!   FIRMWARE_DECODE_5 section 3), the wait after that event; the last event's
//!   wait is ignored. A macro that ends with a key or button still down never
//!   shows it to the host (the end clears every report), so the encoder adds
//!   the releases.
//!
//! A key bound to a macro sends `[6, macro number, run mode, count]`.
use crate::Packet;

/// Where macro data starts, after the offset table.
const DATA_START: usize = 400;
const MIN_PACKETS: usize = 7;
/// Most packets in one write, terminator included. The firmware stores packet
/// n at 0xA000 + 64n; a 49th would land on the Fn keymap page (0xAC00).
pub const MAX_PACKETS: usize = 48;
/// Most events in one macro. The official recorder stops at 60; the
/// firmware has no limit of its own (about 325 events fit in all).
pub const MAX_STEPS: usize = 250;
/// Room in the offset table.
pub const MAX_MACROS: usize = DATA_START / 4;

const DOWN: u8 = 0xb0;
const UP: u8 = 0x30;
const MOUSE_DOWN: u8 = 0x90;
const MOUSE_UP: u8 = 0x10;
const WHEEL: u8 = 0x20;

/// What a step does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// `usage` is a HID keyboard usage (modifiers as 0xE0..=0xE7).
    Key,
    /// `usage` is a button mask (see [`MOUSE_BUTTONS`]).
    Mouse,
    /// One wheel step: `usage` 0xFF scrolls up, 1 down (the keymap's values).
    /// `down` is ignored.
    Wheel,
}

/// Mouse button masks the macro player ORs into the mouse report; the same
/// values a keymap mouse entry uses.
pub const MOUSE_BUTTONS: [(u8, &str); 5] = [
    (0x01, "Left"),
    (0x04, "Middle"),
    (0x02, "Right"),
    (0x10, "Back"),
    (0x08, "Forward"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroStep {
    pub usage: u8,
    pub down: bool,
    /// Wait after this step in 10 ms ticks. The keyboard counts milliseconds,
    /// so this is sent times 10 (0 counts as 1, the official tool's 10 ms
    /// minimum).
    pub delay: u16,
    pub kind: StepKind,
}

/// Milliseconds the keyboard waits for one tick of [`MacroStep::delay`].
pub const MS_PER_TICK: u32 = 10;

/// How many events a step takes: a wheel step sends a second event that
/// carries the wait and makes the keyboard send the wheel, and a third that
/// clears the wheel again.
pub fn step_events(s: &MacroStep) -> usize {
    if s.kind == StepKind::Wheel {
        3
    } else {
        1
    }
}

/// The steps as the keyboard gets them: the macro plus a release for every key
/// and button still down at the end (the end of a macro clears every report,
/// so without these a final press is never seen by the host).
fn with_releases(m: &[MacroStep]) -> Vec<MacroStep> {
    let mut keys: Vec<u8> = Vec::new();
    let mut buttons = 0u8;
    for s in m {
        match (s.kind, s.down) {
            (StepKind::Key, true) if !keys.contains(&s.usage) => keys.push(s.usage),
            (StepKind::Key, false) => keys.retain(|u| *u != s.usage),
            (StepKind::Mouse, true) => buttons |= s.usage,
            (StepKind::Mouse, false) => buttons &= !s.usage,
            _ => {}
        }
    }
    let mut out = m.to_vec();
    let up = |usage: u8, kind: StepKind| MacroStep {
        usage,
        down: false,
        delay: 1,
        kind,
    };
    out.extend(keys.into_iter().rev().map(|u| up(u, StepKind::Key)));
    if buttons != 0 {
        out.push(up(buttons, StepKind::Mouse));
    }
    out
}

/// Events a macro takes on the keyboard, releases included. This is what
/// counts against [`MAX_STEPS`].
pub fn encoded_len(m: &[MacroStep]) -> usize {
    with_releases(m).iter().map(step_events).sum()
}

/// The wait the keyboard is given for a step, in milliseconds.
fn wait_ms(s: &MacroStep) -> u32 {
    u32::from(s.delay.max(1)) * MS_PER_TICK
}

/// The bytes of the events a step becomes.
fn events(s: &MacroStep) -> Vec<[u8; 8]> {
    let ev = |value: u8, kind: u8, ms: u32| {
        [
            0,
            0,
            value,
            kind,
            ms as u8,
            (ms >> 8) as u8,
            (ms >> 16) as u8,
            0x50,
        ]
    };
    let ms = wait_ms(s);
    match s.kind {
        StepKind::Key => vec![ev(s.usage, if s.down { DOWN } else { UP }, ms)],
        StepKind::Mouse => vec![ev(s.usage, if s.down { MOUSE_DOWN } else { MOUSE_UP }, ms)],
        // The wheel value goes out with the next mouse event, so an empty
        // button press follows it and carries the wait, then the wheel is set
        // back to 0 (else every later mouse report repeats the step).
        StepKind::Wheel => vec![
            ev(s.usage, WHEEL, 1),
            ev(0, MOUSE_DOWN, ms),
            ev(0, WHEEL, 1),
        ],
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

/// Packets a write of `macros` takes, terminator included. Same arithmetic as
/// [`encode_macros`]; above [`MAX_PACKETS`] that function refuses.
pub fn packets_needed(macros: &[Vec<MacroStep>]) -> usize {
    let data_len: usize = macros.iter().map(|m| 8 + 8 * encoded_len(m)).sum();
    (DATA_START + data_len).div_ceil(64).max(MIN_PACKETS) + 1
}

/// The packets for a macro write, terminator packet included.
pub fn encode_macros(macros: &[Vec<MacroStep>]) -> Result<Vec<Packet>, MacroError> {
    if macros.len() > MAX_MACROS {
        return Err(MacroError::TooManyMacros);
    }
    if let Some(i) = macros.iter().position(|m| encoded_len(m) > MAX_STEPS) {
        return Err(MacroError::TooManySteps(i));
    }
    let macros: Vec<Vec<[u8; 8]>> = macros
        .iter()
        .map(|m| with_releases(m).iter().flat_map(events).collect())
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
        let [h0, h1] = ((m.len() * 2) as u16).to_le_bytes();
        bytes[offset] = h0;
        bytes[offset + 1] = h1;
        let mut at = offset + 8;
        for e in m {
            bytes[at..at + 8].copy_from_slice(e);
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

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// An offset points outside the data read.
    BadOffset(usize),
    /// A macro header or event doesn't look like what 0x15 writes.
    BadData(usize),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::BadOffset(i) | DecodeError::BadData(i) => {
                write!(f, "macro {} isn't in the expected format", i + 1)
            }
        }
    }
}

/// Inverse of [`encode_macros`]: macros from the packets 0x14 returns (the
/// terminator packet may be missing or present). All zeros or all 0xFF means
/// no macros. Waits are milliseconds on the keyboard and come back as 10 ms
/// ticks (at least 1). A run of events on the same key and direction whose
/// waits are all 255 ms but the last is one step again, the way the older
/// encoder split long waits; anything else stays as raw steps.
pub fn decode_macros(packets: &[Packet]) -> Result<Vec<Vec<MacroStep>>, DecodeError> {
    let bytes: Vec<u8> = packets.iter().flatten().copied().collect();
    if bytes.iter().all(|b| *b == 0) || bytes.iter().all(|b| *b == 0xff) {
        return Ok(Vec::new());
    }
    let mut out: Vec<Vec<MacroStep>> = Vec::new();
    for i in 0..MAX_MACROS {
        let Some(e) = bytes.get(i * 4..i * 4 + 4) else {
            break;
        };
        if e == [0, 0, 0, 0] || e == [0xff; 4] {
            break;
        }
        if e[2] != 0 || e[3] != 0 {
            return Err(DecodeError::BadOffset(i));
        }
        let off = e[0] as usize | (e[1] as usize) << 8;
        if off < DATA_START || off + 8 > bytes.len() {
            return Err(DecodeError::BadOffset(i));
        }
        let count = bytes[off] as usize | (bytes[off + 1] as usize) << 8;
        let n = count / 2;
        if !count.is_multiple_of(2) || n > MAX_STEPS * 2 || off + 8 + 8 * n > bytes.len() {
            return Err(DecodeError::BadData(i));
        }
        let mut steps: Vec<MacroStep> = Vec::with_capacity(n);
        // Each step's wait in milliseconds; turned into ticks at the end.
        let mut waits: Vec<u32> = Vec::with_capacity(n);
        let mut prev_long = false;
        // A wheel step waiting for the empty mouse event that carries its wait,
        // and one that has it and may be followed by the event clearing the wheel.
        let mut wheel_open = false;
        let mut after_carrier = false;
        for k in 0..n {
            let ev = &bytes[off + 8 + 8 * k..off + 16 + 8 * k];
            let ms = ev[4] as u32
                | (ev[5] as u32) << 8
                | (ev[6] as u32) << 16
                | ((ev[7] & 0x0f) as u32) << 24;
            let press = ev[3] & 0x80 != 0;
            let kind = match ev[3] & 0x70 {
                0x30 => StepKind::Key,
                0x10 => StepKind::Mouse,
                0x20 => StepKind::Wheel,
                _ => return Err(DecodeError::BadData(i)),
            };
            let was_carrier = std::mem::take(&mut after_carrier);
            if kind == StepKind::Wheel && was_carrier && ev[2] == 0 {
                // The event that sets the wheel back to 0.
                prev_long = false;
                continue;
            }
            if kind == StepKind::Mouse && wheel_open && ev[2] == 0 && press {
                if let Some(w) = waits.last_mut() {
                    *w = ms;
                }
                wheel_open = false;
                after_carrier = true;
                prev_long = false;
                continue;
            }
            if wheel_open {
                return Err(DecodeError::BadData(i));
            }
            let s = MacroStep {
                usage: ev[2],
                down: kind == StepKind::Wheel || press,
                delay: 0,
                kind,
            };
            wheel_open = kind == StepKind::Wheel;
            match steps.last() {
                Some(p)
                    if prev_long
                        && kind == StepKind::Key
                        && p.kind == StepKind::Key
                        && p.usage == s.usage
                        && p.down == s.down =>
                {
                    if let Some(w) = waits.last_mut() {
                        *w += ms;
                    }
                }
                _ => {
                    steps.push(s);
                    waits.push(ms);
                }
            }
            prev_long = kind == StepKind::Key && ev[4] == 255 && ev[5] == 0 && ev[6] == 0;
        }
        if wheel_open {
            return Err(DecodeError::BadData(i));
        }
        for (st, ms) in steps.iter_mut().zip(waits) {
            let ticks = (ms + MS_PER_TICK / 2) / MS_PER_TICK;
            st.delay = u16::try_from(ticks.max(1)).map_err(|_| DecodeError::BadData(i))?;
        }
        out.push(steps);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_needed_matches_the_encoder() {
        let none: Vec<Vec<MacroStep>> = Vec::new();
        assert_eq!(packets_needed(&none), encode_macros(&none).unwrap().len());
        assert_eq!(packets_needed(&none), 8);
        for n in [1usize, 40, 100] {
            let m: Vec<MacroStep> = (0..n).flat_map(|_| tap(4)).take(n).collect();
            let list = vec![m.clone(), m];
            assert_eq!(packets_needed(&list), encode_macros(&list).unwrap().len());
        }
    }

    fn tap(usage: u8) -> [MacroStep; 2] {
        [
            MacroStep {
                usage,
                down: true,
                delay: 5,
                kind: StepKind::Key,
            },
            MacroStep {
                usage,
                down: false,
                delay: 0,
                kind: StepKind::Key,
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
        // Waits are milliseconds: 5 ticks are 50 ms, 0 counts as one tick.
        assert_eq!(&p[6][24..32], &[0, 0, 0x04, 0xb0, 50, 0, 0, 0x50]);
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
            // The last event is a release, so the encoder adds none.
            let one: Vec<MacroStep> = (0..steps)
                .map(|i: usize| step(4, (steps - i).is_multiple_of(2), 5, StepKind::Key))
                .collect();
            let list = vec![one; macros];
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

    fn step(usage: u8, down: bool, delay: u16, kind: StepKind) -> MacroStep {
        MacroStep {
            usage,
            down,
            delay,
            kind,
        }
    }

    #[test]
    fn a_long_delay_is_one_event_with_a_16_bit_wait() {
        // 6 s = 600 ticks = 6000 ms = 0x1770.
        let m = vec![
            step(4, true, 5, StepKind::Key),
            step(4, false, 600, StepKind::Key),
        ];
        assert_eq!(encoded_len(&m), 2);
        let p = encode_macros(std::slice::from_ref(&m)).unwrap();
        assert_eq!(&p[6][16..18], &[4, 0]);
        assert_eq!(&p[6][32..40], &[0, 0, 4, 0x30, 0x70, 0x17, 0, 0x50]);
        assert_eq!(decode_macros(&p).unwrap(), vec![m]);
    }

    #[test]
    fn old_split_waits_still_read_back_as_one_step() {
        let mut p = encode_macros(&[vec![step(4, true, 5, StepKind::Key)]]).unwrap();
        // Rewrite as the old encoding: 255 + 255 + 90 on the same event.
        p[6][16] = 6;
        for (k, d) in [255u8, 255, 90].into_iter().enumerate() {
            let at = 24 + 8 * k;
            p[6][at..at + 8].copy_from_slice(&[0, 0, 4, 0x30, d, 0, 0, 0x50]);
        }
        let m = decode_macros(&p).unwrap();
        // 255 + 255 + 90 ms.
        assert_eq!(m, vec![vec![step(4, false, 60, StepKind::Key)]]);
    }

    #[test]
    fn mouse_click_and_wheel_round_trip() {
        let m = vec![
            step(0x01, true, 3, StepKind::Mouse),
            step(0x01, false, 7, StepKind::Mouse),
            step(0x01, true, 20, StepKind::Wheel),
            step(0xff, true, 4, StepKind::Wheel),
        ];
        assert_eq!(encoded_len(&m), 8);
        let p = encode_macros(std::slice::from_ref(&m)).unwrap();
        assert_eq!(p[6][16], 16);
        let flat: Vec<u8> = p.iter().flatten().copied().collect();
        let ev = |i: usize| &flat[408 + 8 * i..416 + 8 * i];
        assert_eq!(ev(0), &[0, 0, 1, 0x90, 30, 0, 0, 0x50]);
        assert_eq!(ev(1), &[0, 0, 1, 0x10, 70, 0, 0, 0x50]);
        // The wheel goes first, an empty press then carries the wait, then
        // the wheel is set back to 0.
        assert_eq!(ev(2), &[0, 0, 1, 0x20, 1, 0, 0, 0x50]);
        assert_eq!(ev(3), &[0, 0, 0, 0x90, 200, 0, 0, 0x50]);
        assert_eq!(ev(4), &[0, 0, 0, 0x20, 1, 0, 0, 0x50]);
        assert_eq!(ev(5), &[0, 0, 0xff, 0x20, 1, 0, 0, 0x50]);
        assert_eq!(ev(6), &[0, 0, 0, 0x90, 40, 0, 0, 0x50]);
        assert_eq!(ev(7), &[0, 0, 0, 0x20, 1, 0, 0, 0x50]);
        assert_eq!(decode_macros(&p).unwrap(), vec![m]);
    }

    #[test]
    fn a_macro_over_127_events_has_a_16_bit_header() {
        let m: Vec<MacroStep> = (0..200usize)
            .map(|i| step(4, i.is_multiple_of(2), 1, StepKind::Key))
            .collect();
        let p = encode_macros(std::slice::from_ref(&m)).unwrap();
        assert_eq!(u16::from_le_bytes([p[6][16], p[6][17]]), 400);
        assert_eq!(decode_macros(&p).unwrap(), vec![m]);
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
                kind: StepKind::Key,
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

    #[test]
    fn decode_round_trips() {
        let a = tap(0x04).to_vec();
        let b = vec![
            MacroStep {
                usage: 0xe1,
                down: true,
                delay: 1,
                kind: StepKind::Key,
            },
            MacroStep {
                usage: 0x05,
                down: true,
                delay: 7,
                kind: StepKind::Key,
            },
            MacroStep {
                usage: 0x05,
                down: false,
                delay: 600,
                kind: StepKind::Key,
            },
            MacroStep {
                usage: 0xe1,
                down: false,
                delay: 255,
                kind: StepKind::Key,
            },
        ];
        let c = vec![];
        let list = vec![a, b, c, tap(0x2c).to_vec()];
        let p = encode_macros(&list).unwrap();
        let mut want = list.clone();
        // A delay of 0 is written as one tick (10 ms).
        want[0][1].delay = 1;
        want[3][1].delay = 1;
        assert_eq!(decode_macros(&p).unwrap(), want);
    }

    #[test]
    fn decode_merges_split_delays_only_when_recognisable() {
        let m = vec![MacroStep {
            usage: 4,
            down: true,
            delay: 900,
            kind: StepKind::Key,
        }];
        let p = encode_macros(std::slice::from_ref(&m)).unwrap();
        // The key is still down at the end, so a release was added.
        let mut want = m.clone();
        want.push(step(4, false, 1, StepKind::Key));
        assert_eq!(decode_macros(&p).unwrap(), vec![want]);
        // Two real presses of the same key, the first waiting 255: merged
        // (can't be told apart); one waiting 254 stays two steps.
        let two = vec![
            MacroStep {
                usage: 4,
                down: true,
                delay: 254,
                kind: StepKind::Key,
            },
            MacroStep {
                usage: 4,
                down: true,
                delay: 3,
                kind: StepKind::Key,
            },
        ];
        let p = encode_macros(std::slice::from_ref(&two)).unwrap();
        let mut want = two.clone();
        want.push(step(4, false, 1, StepKind::Key));
        assert_eq!(decode_macros(&p).unwrap(), vec![want]);
    }

    #[test]
    fn a_macro_ending_with_a_press_gets_the_release() {
        // Key 4 and the left button end down; the keyboard would drop both.
        let m = vec![
            step(4, true, 2, StepKind::Key),
            step(0x01, true, 2, StepKind::Mouse),
        ];
        assert_eq!(encoded_len(&m), 4);
        let p = encode_macros(std::slice::from_ref(&m)).unwrap();
        let ev = |i: usize| &p[6][24 + 8 * i..32 + 8 * i];
        assert_eq!(ev(2), &[0, 0, 4, 0x30, 10, 0, 0, 0x50]);
        assert_eq!(ev(3), &[0, 0, 1, 0x10, 10, 0, 0, 0x50]);
        // Released macros are left alone.
        let tapped = tap(4).to_vec();
        assert_eq!(encoded_len(&tapped), 2);
        assert_eq!(with_releases(&tapped), tapped);
    }

    #[test]
    fn waits_are_written_as_milliseconds() {
        for (ticks, ms) in [(0u16, 10u32), (1, 10), (5, 50), (600, 6000), (6553, 65530)] {
            let e = events(&step(4, true, ticks, StepKind::Key))[0];
            let got = e[4] as u32 | (e[5] as u32) << 8 | (e[6] as u32) << 16;
            assert_eq!(got, ms, "{ticks} ticks");
        }
        // The longest wait still fits the 3 bytes.
        let e = events(&step(4, true, u16::MAX, StepKind::Key))[0];
        assert_eq!([e[4], e[5], e[6]], [0xf6, 0xff, 0x09]);
    }

    #[test]
    fn a_wait_of_a_hundred_milliseconds_reads_back_as_ten_ticks() {
        let mut p = encode_macros(&[vec![step(4, false, 1, StepKind::Key)]]).unwrap();
        p[6][28] = 100;
        assert_eq!(
            decode_macros(&p).unwrap(),
            vec![vec![step(4, false, 10, StepKind::Key)]]
        );
    }

    #[test]
    fn decode_empty_memory() {
        assert_eq!(
            decode_macros(&vec![[0; 64]; 48]).unwrap(),
            Vec::<Vec<MacroStep>>::new()
        );
        assert_eq!(
            decode_macros(&vec![[0xff; 64]; 48]).unwrap(),
            Vec::<Vec<MacroStep>>::new()
        );
        assert_eq!(decode_macros(&[]).unwrap(), Vec::<Vec<MacroStep>>::new());
    }

    #[test]
    fn decode_pads_with_zero_packets() {
        let list = vec![tap(0x04).to_vec()];
        let mut p = encode_macros(&list).unwrap();
        p.resize(48, [0; 64]);
        assert_eq!(decode_macros(&p).unwrap().len(), 1);
    }

    #[test]
    fn decode_rejects_garbage() {
        let mut p = vec![[0u8; 64]; 48];
        p[0][..4].copy_from_slice(&[0x00, 0x7f, 0, 0]);
        assert!(decode_macros(&p).is_err());
        let mut p = encode_macros(&[tap(4).to_vec()]).unwrap();
        p[6][27] = 0x41; // not a key, mouse or wheel event
        assert!(decode_macros(&p).is_err());
    }
}
