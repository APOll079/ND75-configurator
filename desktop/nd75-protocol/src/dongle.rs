//! The 2.4G dongle's own protocol (see `docs/FIRMWARE_NOTES.md`, rounds 9 and
//! 9b). 32-byte frames: `[0]` command, `[1]` length, `[2]` chunk, `[3..30]`
//! data, `[31]` sum of bytes 0..30. Only the two read commands the Windows
//! driver uses are here: device info (0x02) and battery percent (0x20).
//!
//! A reply is only the command, length and chunk of what it answers, so a late
//! one looks like the answer to the next frame of the same kind. Frames go one
//! at a time; after one that was not answered in time, nothing more is sent
//! until an info read with a number of its own has come back. Replies arrive in
//! order, so by then every older one is in and thrown away.
use crate::{Error, Result, Transport};
use hidapi::HidApi;
use std::time::Duration;

/// (vendor, product) pairs seen: the driver's dongle and the Microdia one.
pub const DONGLE_IDS: [(u16, u16); 2] = [(0x05AC, 0x024F), (0x0C45, 0xFEFE)];
/// The vendor interface the driver talks to (`MI_03`).
const INTERFACE: i32 = 3;

pub const CMD_INFO: u8 = 0x02;
pub const CMD_BATTERY: u8 = 0x20;
/// Writes the lighting state (the radio twin of USB 0x13). One frame, data is
/// the first 28 bytes of the 64-byte state packet (its `AA 55` sits at 14, 15).
pub const CMD_RGB: u8 = 0x05;
/// Music bars: the keyboard draws 15 columns of up to 6 LEDs itself, from a
/// level per column and a colour index for lit and unlit LEDs (RAM only; it
/// returns to the normal lighting by itself when frames stop).
pub const CMD_MUSIC: u8 = 0x0b;
/// Per-key colours: the same 576-byte page the USB path writes to flash
/// `0x9C00`, in 21 frames of 28 bytes (the last one 16). The keyboard erases
/// the page when frame 0 lands, so all frames must follow.
pub const CMD_PERKEY: u8 = 0x14;
pub const PERKEY_FRAMES: usize = 21;
/// Base keymap and Fn keymap pages (same 576-byte page and 21 frames).
pub const CMD_KEYMAP_BASE: u8 = 0x10;
pub const CMD_KEYMAP_FN: u8 = 0x12;
/// Settings (one frame, first 28 bytes of the page) and the screen clock.
pub const CMD_SETTINGS: u8 = 0x07;
pub const CMD_CLOCK: u8 = 0x0c;
/// Macros, 28 bytes a frame from `0xA000`. Frame 109 would run 8 bytes past
/// the macro area and erase the Fn keymap page, so only 109 frames exist.
pub const CMD_MACROS: u8 = 0x09;
pub const MACRO_FRAMES: usize = 109;

/// Do these macro packets fit the 109 frames? Data in the last 20 bytes of
/// the 3072-byte area can't be sent over 2.4G.
pub fn macros_fit(packets: &[crate::Packet]) -> bool {
    packets
        .iter()
        .flatten()
        .skip(MACRO_FRAMES * 28)
        .all(|&b| b == 0)
}

/// Most bytes a paged write command may carry (the page's size; the macro area
/// stops 20 bytes short of its 3072), or `None` for a command that is not a
/// paged write. The keyboard does not check the chunk number: it
/// writes 28 bytes at `page + chunk * 28` and erases a flash page whenever a
/// write lands on a 1 KB boundary, so a chunk past the end of the page would
/// erase the next page. In the emulator that reaches the lighting page, the Fn
/// keymap and the firmware's own code (docs/FIRMWARE_DECODE_4.md, section 10).
pub fn max_bytes(cmd: u8) -> Option<usize> {
    match cmd {
        CMD_PERKEY | CMD_KEYMAP_BASE | CMD_KEYMAP_FN => Some(PAGE_BYTES),
        CMD_MACROS => Some(MACRO_FRAMES * 28),
        _ => None,
    }
}

/// A keymap or per-key page: 9 packets of 64 bytes, 21 frames of 28 (the last 16).
const PAGE_BYTES: usize = 576;

/// Refuses a paged write that would run past its page, before anything is sent.
pub fn check_page_write(cmd: u8, len: usize) -> Result<()> {
    let Some(max) = max_bytes(cmd) else {
        return Err(Error::Unexpected(format!(
            "command {cmd:#04x} is not a paged write"
        )));
    };
    if len > max {
        return Err(Error::Unexpected(format!(
            "{len} bytes for command {cmd:#04x}, at most {max} fit in its page"
        )));
    }
    Ok(())
}

/// The frames for `data` (report id included): 28 bytes each, the last one
/// as long as what is left. The frame number is the chunk byte.
pub fn page_frames(cmd: u8, data: &[u8]) -> Vec<[u8; 33]> {
    data.chunks(28)
        .enumerate()
        .map(|(i, c)| {
            let mut f = [0u8; 33];
            f[1] = cmd;
            f[2] = c.len() as u8;
            f[3] = i as u8;
            f[4..4 + c.len()].copy_from_slice(c);
            f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
            f
        })
        .collect()
}

/// The frames for a per-key page.
pub fn perkey_frames(page: &crate::keymap::Layer9) -> Vec<[u8; 33]> {
    let flat: Vec<u8> = page.iter().flatten().copied().collect();
    page_frames(CMD_PERKEY, &flat)
}

/// Columns the keyboard draws.
pub const MUSIC_COLUMNS: usize = 15;
/// Highest level per column.
pub const MUSIC_ROWS: u8 = 6;

/// The bars frame, report id included: `[3]` colour index of lit LEDs, `[4]`
/// of the rest, `[6..21]` the column levels (0..=6).
pub fn music_frame(lit: u8, rest: u8, levels: &[u8; MUSIC_COLUMNS]) -> [u8; 33] {
    let mut f = [0u8; 33];
    f[1] = CMD_MUSIC;
    f[2] = 0x1c;
    f[4] = lit;
    f[5] = rest;
    for (i, l) in levels.iter().enumerate() {
        f[7 + i] = (*l).min(MUSIC_ROWS);
    }
    f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f
}

/// Nothing came back: the usual cause is a keyboard that has gone to sleep (a
/// key press wakes it; the first frame is lost).
fn asleep(what: &str) -> Error {
    Error::Unexpected(format!(
        "the keyboard did not answer {what}. It may be asleep: press a key on it and try again"
    ))
}

/// A frame with report id 0 in front, as hidapi writes it.
pub fn frame(cmd: u8, len: u8) -> [u8; 33] {
    let mut f = [0u8; 33];
    f[1] = cmd;
    f[2] = len;
    f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f
}

/// Whether `reply` (32 bytes, no report id) is a valid answer to `cmd`/`len`.
pub fn reply_ok(reply: &[u8], cmd: u8, len: u8) -> bool {
    reply.len() >= 32
        && reply[0] == cmd
        && reply[1] == len
        && reply[2] == 0
        && reply[..31].iter().fold(0u8, |a, &b| a.wrapping_add(b)) == reply[31]
}

/// Sends per write, the first one included.
const SENDS: usize = 3;

/// Runs a write, again if its reply went missing. The keyboard sends each reply
/// once, so a lost one says nothing about the write itself. `once` must send the
/// whole page: its first frame erases, so flash is never written twice without
/// an erase between. Gives up when the keyboard does not answer a read either.
fn resend<T>(
    link: &mut T,
    once: impl Fn(&mut T) -> Result<()>,
    answers: impl Fn(&mut T) -> bool,
) -> Result<()> {
    let mut last = once(link);
    for _ in 1..SENDS {
        if !matches!(last, Err(Error::Unexpected(_))) || !answers(link) {
            break;
        }
        last = once(link);
    }
    last
}

pub struct Dongle {
    dev: Box<dyn Transport>,
    /// When the keyboard last answered. Its idle timer (60 s at the shortest)
    /// is reset by every command frame except battery and music bars.
    last_contact: std::time::Instant,
    /// A reply may still be on its way: the number of the first info read
    /// sent since, or `None` when none has been sent yet.
    stale: Option<Option<u8>>,
    number: u8,
}

/// Info reads sent, and how long each is waited for, before giving up on
/// getting back in step.
const RESYNC_SENDS: usize = 4;
const RESYNC_WAIT: Duration = Duration::from_millis(400);

/// How long after an answer the keyboard is taken to be awake still.
const AWAKE_FOR: Duration = Duration::from_secs(10);

/// Whether the keyboard should be asked before a write, `since` its last answer.
pub fn awake_check_due(since: Duration) -> bool {
    since >= AWAKE_FOR
}

/// Whether a dongle is on the bus.
pub fn is_present() -> bool {
    HidApi::new()
        .map(|api| {
            api.device_list()
                .any(|d| DONGLE_IDS.contains(&(d.vendor_id(), d.product_id())))
        })
        .unwrap_or(false)
}

impl Dongle {
    pub fn open() -> Result<Self> {
        let api = HidApi::new().map_err(|e| Error::Io(e.to_string()))?;
        let info = api
            .device_list()
            .find(|d| {
                DONGLE_IDS.contains(&(d.vendor_id(), d.product_id()))
                    && d.interface_number() == INTERFACE
            })
            .ok_or(Error::NotFound)?;
        Ok(Self::over(crate::hid::open(info, &api)?))
    }

    /// A dongle behind an already open config interface.
    pub fn over(dev: Box<dyn Transport>) -> Self {
        Self {
            dev,
            last_contact: std::time::Instant::now(),
            stale: None,
            number: 0,
        }
    }

    /// Sends one frame; the report id in front is hidapi's business.
    fn send(&mut self, f: &[u8; 33]) -> Result<()> {
        self.dev.send_output(&f[1..])
    }

    /// The next report that comes in within `ms`.
    fn receive(&mut self, ms: u64) -> Result<Option<Vec<u8>>> {
        self.dev.read_input(Duration::from_millis(ms))
    }

    /// Before every exchange: throws away what has already come in and, after
    /// a missed reply, gets back in step.
    fn resync(&mut self) -> Result<()> {
        if let Some(first) = self.stale {
            let mut first = first;
            let mut back = false;
            let mut unnumbered = 0;
            'sends: for _ in 0..RESYNC_SENDS {
                // 0 is what a plain info read carries.
                self.number = if self.number == u8::MAX {
                    1
                } else {
                    self.number + 1
                };
                let from = *first.get_or_insert(self.number);
                self.stale = Some(first);
                let mut f = frame(CMD_INFO, 0);
                f[3] = self.number;
                f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
                self.send(&f)?;
                let sent = std::time::Instant::now();
                while sent.elapsed() < RESYNC_WAIT {
                    let Some(buf) = self.receive(10)? else {
                        continue;
                    };
                    let ours = buf.len() >= 32
                        && buf[..2] == [CMD_INFO, 0]
                        && buf[2] != 0
                        && buf[2].wrapping_sub(from) <= self.number.wrapping_sub(from);
                    if ours {
                        back = true;
                        self.last_contact = std::time::Instant::now();
                        break 'sends;
                    }
                    if reply_ok(&buf, CMD_INFO, 0) {
                        unnumbered += 1;
                    }
                }
            }
            // A dongle or firmware that answers without the number: with the
            // replies in and a wait after the last, it is in step all the same.
            if unnumbered >= 2 {
                back = true;
                self.last_contact = std::time::Instant::now();
            }
            if !back {
                return Err(Error::Timeout("the dongle"));
            }
            self.stale = None;
        }
        for _ in 0..64 {
            if self.receive(0)?.is_none() {
                break;
            }
        }
        Ok(())
    }

    /// Before a write: if the keyboard hasn't answered for a while, ask once
    /// (a plain info read, which also resets its idle timer) and retry a few
    /// times, since the first frame to a sleeping keyboard is probably lost.
    /// Fails with a message that says to press a key.
    pub fn ensure_awake(&mut self) -> Result<()> {
        if !awake_check_due(self.last_contact.elapsed()) {
            return Ok(());
        }
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(500));
            }
            match self.info() {
                Ok(_) => return Ok(()),
                Err(Error::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Err(Error::Unexpected(
            "the keyboard did not answer. It may be asleep: press a key on it and try again".into(),
        ))
    }

    /// One info read to keep the idle timer from running out during a long
    /// stream (music bars don't reset it). A missed answer is not an error.
    pub fn keep_awake(&mut self) {
        let _ = self.info();
    }

    /// Writes one command and waits for its echo, as the driver does: up to
    /// 20 reads, 10 ms apart. Returns the 32-byte reply.
    fn ask(&mut self, cmd: u8, len: u8) -> Result<[u8; 32]> {
        self.resync()?;
        self.send(&frame(cmd, len))?;
        for _ in 0..20 {
            match self.receive(10)? {
                Some(buf) if reply_ok(&buf, cmd, len) => {
                    let mut r = [0u8; 32];
                    r.copy_from_slice(&buf[..32]);
                    self.last_contact = std::time::Instant::now();
                    return Ok(r);
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.stale = Some(None);
        Err(Error::Timeout("the dongle"))
    }

    /// Sends the lighting state and returns the raw 32-byte reply. Only for the
    /// hardware probe; the app does not call this yet.
    pub fn write_rgb(&mut self, state: &crate::rgb::RgbState) -> Result<[u8; 32]> {
        let page = crate::rgb::encode_rgb_state(state);
        let mut f = [0u8; 33];
        f[1] = CMD_RGB;
        f[2] = 1;
        f[4..32].copy_from_slice(&page[..28]);
        f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        self.resync()?;
        self.send(&f)?;
        for _ in 0..20 {
            match self.receive(10)? {
                Some(buf) if buf.len() >= 32 && buf[0] == CMD_RGB => {
                    let mut r = [0u8; 32];
                    r.copy_from_slice(&buf[..32]);
                    return Ok(r);
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.stale = Some(None);
        Err(Error::Timeout("the dongle"))
    }

    /// Sends one frame and waits for the keyboard to echo its first three
    /// bytes, as the driver does: `tries` reads, 10 ms apart (frames that
    /// erase flash need many). On failure the message says what came back.
    fn send_acked(&mut self, f: &[u8; 33], tries: usize, what: &str) -> Result<()> {
        match self.resync() {
            Ok(()) => {}
            Err(Error::Timeout(_)) => return Err(asleep(what)),
            Err(e) => return Err(e),
        }
        self.send(f)?;
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..tries {
            match self.receive(10)? {
                Some(buf) if buf.len() >= 32 && buf[..3] == f[1..4] => {
                    self.last_contact = std::time::Instant::now();
                    return Ok(());
                }
                Some(buf) => {
                    let h: String = buf[..6.min(buf.len())]
                        .iter()
                        .map(|b| format!("{b:02x} "))
                        .collect();
                    if seen.len() < 3 && !seen.contains(&h) {
                        seen.push(h);
                    }
                }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.stale = Some(None);
        if seen.is_empty() {
            return Err(asleep(what));
        }
        Err(Error::Unexpected(format!(
            "the keyboard did not acknowledge {what} (other replies: {})",
            seen.join("| ").trim_end()
        )))
    }

    /// Writes data as frames of 28 bytes under command `cmd`. The keyboard
    /// erases flash while handling the first frame, so that one gets a long
    /// wait.
    pub fn write_page(&mut self, cmd: u8, data: &[u8]) -> Result<()> {
        check_page_write(cmd, data.len())?;
        resend(self, |d| d.write_page_once(cmd, data), |d| d.info().is_ok())
    }

    fn write_page_once(&mut self, cmd: u8, data: &[u8]) -> Result<()> {
        let total = data.len().div_ceil(28);
        for (i, f) in page_frames(cmd, data).iter().enumerate() {
            let tries = if i == 0 { 150 } else { 30 };
            self.send_acked(f, tries, &format!("chunk {} of {total}", i + 1))?;
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// A 9-packet page (keymap or per-key colours) under `cmd`.
    pub fn write_layer9(&mut self, cmd: u8, page: &crate::keymap::Layer9) -> Result<()> {
        let flat: Vec<u8> = page.iter().flatten().copied().collect();
        self.write_page(cmd, &flat)
    }

    /// The per-key page (`0x14`, 21 frames).
    pub fn write_perkey(&mut self, page: &crate::keymap::Layer9) -> Result<()> {
        self.write_layer9(CMD_PERKEY, page)
    }

    /// The macro area: `packets` laid end to end (3072 bytes at most), sent as
    /// all 109 frames so every flash page of it is rewritten. Refuses data in
    /// the last 20 bytes, which no frame can reach.
    pub fn write_macros(&mut self, packets: &[crate::Packet]) -> Result<()> {
        let mut flat: Vec<u8> = packets.iter().flatten().copied().collect();
        flat.resize(3072, 0);
        if !macros_fit(packets) {
            return Err(Error::Unexpected(crate::device::MSG_RADIO_MACROS.into()));
        }
        self.write_page(CMD_MACROS, &flat[..MACRO_FRAMES * 28])
    }

    /// One frame carrying the first 28 bytes of a USB page: the radio form of
    /// the lighting state (`0x05`), settings (`0x07`) and clock (`0x0C`).
    pub fn write_single(&mut self, cmd: u8, page: &crate::Packet) -> Result<()> {
        let mut f = page_frames(cmd, &page[..28])[0];
        f[2] = if cmd == CMD_RGB { 1 } else { 0x1c };
        f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        resend(
            self,
            |d| d.send_acked(&f, 60, "the write"),
            |d| d.info().is_ok(),
        )
    }

    /// One bars frame. The reply (an echo) is read if it is there but not
    /// waited for. Returns an error only when the write itself fails.
    pub fn write_music(&mut self, lit: u8, rest: u8, levels: &[u8; MUSIC_COLUMNS]) -> Result<()> {
        self.send(&music_frame(lit, rest, levels))?;
        let _ = self.receive(5);
        Ok(())
    }

    /// The keyboard's own info page, forwarded: bytes 3..31 of the reply.
    pub fn info(&mut self) -> Result<[u8; 28]> {
        let r = self.ask(CMD_INFO, 0)?;
        let mut o = [0u8; 28];
        o.copy_from_slice(&r[3..31]);
        Ok(o)
    }

    /// Battery percent 0..=100. `None` when the dongle reports 0 (the driver
    /// ignores that too: the keyboard is asleep or not linked).
    pub fn battery_percent(&mut self) -> Result<Option<u8>> {
        let r = self.ask(CMD_BATTERY, 1)?;
        Ok((r[3] != 0).then_some(r[3].min(100)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_counts_as_awake_for_ten_seconds() {
        assert!(!awake_check_due(Duration::from_secs(0)));
        assert!(!awake_check_due(Duration::from_millis(9_999)));
        assert!(awake_check_due(Duration::from_secs(10)));
        assert!(awake_check_due(Duration::from_secs(300)));
    }

    /// Counts sends; replies are lost until send number `ok_at`.
    struct Lossy {
        sends: usize,
        ok_at: usize,
        awake: bool,
    }

    fn run(ok_at: usize, awake: bool, err: fn() -> Error) -> (bool, usize) {
        let mut l = Lossy {
            sends: 0,
            ok_at,
            awake,
        };
        let r = resend(
            &mut l,
            |l| {
                l.sends += 1;
                if l.sends >= l.ok_at {
                    Ok(())
                } else {
                    Err(err())
                }
            },
            |l| l.awake,
        );
        (r.is_ok(), l.sends)
    }

    /// Answers every frame, `late` frames behind; loses the replies listed.
    #[derive(Default)]
    struct Air {
        sent: usize,
        lost: Vec<usize>,
        late: Vec<usize>,
        /// Info replies come back without the number.
        unnumbered: bool,
        held: std::collections::VecDeque<Vec<u8>>,
        replies: std::collections::VecDeque<Vec<u8>>,
    }

    impl Transport for std::sync::Arc<std::sync::Mutex<Air>> {
        fn send_feature(&mut self, _: &crate::Packet) -> Result<()> {
            unreachable!()
        }
        fn receive_feature(&mut self) -> Result<crate::Packet> {
            unreachable!()
        }
        fn send_output(&mut self, f: &[u8]) -> Result<()> {
            let mut a = self.lock().unwrap();
            a.sent += 1;
            let n = a.sent;
            let mut r = vec![0; 32];
            r[..3].copy_from_slice(&f[..3]);
            if a.unnumbered && f[0] == CMD_INFO {
                r[2] = 0;
            }
            r[31] = r[..31].iter().fold(0u8, |a, &b| a.wrapping_add(b));
            if a.late.contains(&n) {
                a.held.push_back(r);
            } else if !a.lost.contains(&n) {
                // In order: what was held back comes first.
                while let Some(h) = a.held.pop_front() {
                    a.replies.push_back(h);
                }
                a.replies.push_back(r);
            }
            Ok(())
        }
        fn read_input(&mut self, _: Duration) -> Result<Option<Vec<u8>>> {
            Ok(self.lock().unwrap().replies.pop_front())
        }
    }

    #[test]
    fn a_late_reply_is_not_taken_for_the_next_frame() {
        let air = std::sync::Arc::new(std::sync::Mutex::new(Air {
            late: vec![1],
            lost: vec![3],
            ..Air::default()
        }));
        let mut d = Dongle::over(Box::new(air.clone()));
        let f = page_frames(CMD_SETTINGS, &[0; 28])[0];
        assert!(d.send_acked(&f, 3, "a frame").is_err());
        // The info read brings the late reply in and drops it; then the same
        // frame is lost, and nothing left over can stand in for its reply.
        assert!(d.send_acked(&f, 3, "a frame").is_err());
        assert!(d.send_acked(&f, 3, "a frame").is_ok());
        assert_eq!(air.lock().unwrap().sent, 5);
    }

    #[test]
    fn a_dongle_that_drops_the_number_still_gets_back_in_step() {
        let air = std::sync::Arc::new(std::sync::Mutex::new(Air {
            late: vec![1],
            unnumbered: true,
            ..Air::default()
        }));
        let mut d = Dongle::over(Box::new(air.clone()));
        let f = page_frames(CMD_SETTINGS, &[0; 28])[0];
        assert!(d.send_acked(&f, 3, "a frame").is_err());
        assert!(d.send_acked(&f, 3, "a frame").is_ok());
        assert_eq!(air.lock().unwrap().sent, 2 + RESYNC_SENDS);
    }

    #[test]
    fn a_lost_reply_is_sent_again() {
        let lost = || Error::Unexpected("no reply".into());
        assert_eq!(run(1, true, lost), (true, 1));
        assert_eq!(run(2, true, lost), (true, 2));
        assert_eq!(run(3, true, lost), (true, 3));
        assert_eq!(run(9, true, lost), (false, SENDS));
        // Asleep or out of range: no point in sending again.
        assert_eq!(run(2, false, lost), (false, 1));
        // The dongle itself is gone.
        assert_eq!(run(2, true, || Error::Io("gone".into())), (false, 1));
    }

    #[test]
    fn a_paged_write_cannot_run_past_its_page() {
        // The real pages fit exactly.
        assert!(check_page_write(CMD_PERKEY, 576).is_ok());
        assert!(check_page_write(CMD_KEYMAP_BASE, 576).is_ok());
        assert!(check_page_write(CMD_KEYMAP_FN, 576).is_ok());
        assert!(check_page_write(CMD_MACROS, MACRO_FRAMES * 28).is_ok());
        // One frame more would erase the next page.
        assert!(check_page_write(CMD_PERKEY, 576 + 1).is_err());
        assert!(check_page_write(CMD_KEYMAP_FN, 22 * 28).is_err());
        assert_eq!(576usize.div_ceil(28), PERKEY_FRAMES);
        assert!(check_page_write(CMD_MACROS, MACRO_FRAMES * 28 + 1).is_err());
        // Commands that are not paged writes are refused.
        for c in [
            CMD_RGB,
            CMD_SETTINGS,
            CMD_CLOCK,
            CMD_MUSIC,
            0x0F,
            0x1F,
            0x7F,
            0x80,
        ] {
            assert!(check_page_write(c, 28).is_err());
        }
    }

    #[test]
    fn frames_match_the_hardware_capture() {
        let f = frame(CMD_INFO, 0);
        assert_eq!((f[0], f[1], f[2], f[32]), (0, 2, 0, 2));
        let f = frame(CMD_BATTERY, 1);
        assert_eq!((f[1], f[2], f[3], f[32]), (0x20, 1, 0, 0x21));
    }

    #[test]
    fn perkey_frames_reassemble_the_page() {
        use crate::perkey::{blank_perkey, patch_perkey};
        let page = patch_perkey(
            &blank_perkey(),
            &[(3, Some([1, 2, 3])), (143, Some([9, 8, 7]))],
        );
        let frames = perkey_frames(&page);
        assert_eq!(frames.len(), PERKEY_FRAMES);
        let mut data = Vec::new();
        for (i, f) in frames.iter().enumerate() {
            assert_eq!((f[1], f[3] as usize), (CMD_PERKEY, i));
            let n = if i == PERKEY_FRAMES - 1 { 16 } else { 28 };
            assert_eq!(f[2] as usize, if n == 28 { 0x1c } else { n });
            data.extend_from_slice(&f[4..4 + n]);
            assert!(f[4 + n..32].iter().all(|&b| b == 0));
            assert_eq!(f[32], f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b)));
        }
        let flat: Vec<u8> = page.iter().flatten().copied().collect();
        assert_eq!(data, flat);
        // The page's AA 55 sits at offset 574, in the last frame.
        assert_eq!(&data[574..], &[0xaa, 0x55]);
    }

    #[test]
    fn macros_fit_checks_the_last_20_bytes() {
        let mut p = vec![[0u8; 64]; 48];
        p[0][0] = 1;
        assert!(macros_fit(&p));
        p[47][63] = 1;
        assert!(!macros_fit(&p));
        // Fewer packets never reach the tail.
        assert!(macros_fit(&p[..40]));
    }

    #[test]
    fn music_frame_layout() {
        let mut lv = [0u8; MUSIC_COLUMNS];
        lv[0] = 6;
        lv[14] = 9;
        let f = music_frame(3, 1, &lv);
        // payload [0]=cmd [1]=len [2]=chunk [3]=lit [4]=rest [5]=0 [6..21]=levels
        assert_eq!(&f[1..5], &[0x0b, 0x1c, 0, 3]);
        assert_eq!((f[5], f[6]), (1, 0));
        assert_eq!((f[7], f[21]), (6, 6));
        let sum = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        assert_eq!(f[32], sum);
    }

    #[test]
    fn replies_from_the_capture_pass() {
        let mut r = [0u8; 32];
        r[..3].copy_from_slice(&[0x20, 1, 0]);
        r[3] = 0x64;
        r[31] = 0x85;
        assert!(reply_ok(&r, CMD_BATTERY, 1));
        r[31] = 0x84;
        assert!(!reply_ok(&r, CMD_BATTERY, 1));
        let mut i = [0u8; 32];
        i[..11].copy_from_slice(&[2, 0, 0, 0x40, 0x30, 0, 0, 0xb5, 0x36, 0xa7, 0x2b]);
        i[11] = 3;
        i[12] = 1;
        i[13] = 0xff;
        i[14] = 0xff;
        i[31] = 0x31;
        assert!(reply_ok(&i, CMD_INFO, 0));
    }
}
