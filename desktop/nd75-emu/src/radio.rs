//! The radio module on the keyboard's UART, and the 2.4G dongle or Bluetooth
//! host behind it. The module's firmware is not available: what it must do is
//! taken from the microcontroller's side (docs/FIRMWARE_DECODE_5.md section 1,
//! FIRMWARE_UI_WIRELESS.md section 2), the dongle from FIRMWARE_NOTES.md
//! rounds 9, 9b and 10c. Times marked "assumed" are nobody's measurement.

use crate::board::HZ;
use crate::{Emu, Emulator};
use nd75_protocol::{Error, Packet, Result, Transport};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MS: u64 = HZ / 1000;
/// Assumed: an ACK starts 0.3 ms after the frame; the MCU waits 6 ms.
const ACK_AFTER: u64 = 14_000;
/// Assumed: from the mode command to link up.
const LINK_AFTER: u64 = HZ;
/// Assumed: from the pair command until a host has paired.
const PAIR_AFTER: u64 = 3 * HZ;
/// Assumed: the module gives up pairing when the MCU's screen does (60 s).
const PAIR_WINDOW: u64 = 60 * HZ;
/// Assumed: from "the host is back" to link up.
const RECONNECT_AFTER: u64 = HZ / 2;
/// Assumed: a config frame's way through the air, each direction.
const AIR: u64 = MS;

const ACK: [u8; 3] = [0x61, 0x0D, 0x0A];
/// The 2.4G dongle's slot; 1 to 5 are Bluetooth.
pub const DONGLE: u8 = 0;
/// Reports, replies and logged frames kept.
const KEPT: usize = 256;

/// What goes wrong on the radio side. The default is nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Conditions {
    /// The module takes nothing and says nothing.
    pub silent: bool,
    pub out_of_range: bool,
    /// Only matters for 2.4G.
    pub dongle_unplugged: bool,
    /// The computer or phone is off.
    pub host_off: bool,
    /// Reports, config frames and replies lost in the air, in percent.
    pub loss_percent: u8,
    /// Added to every ACK. Over about 5 ms the keyboard sends again.
    pub ack_delay_ms: u16,
    /// Added to every config reply on its way to the computer.
    pub reply_delay_ms: u16,
    pub never_links: bool,
    pub refuse_pairing: bool,
    /// Makes the losses repeatable.
    pub seed: u64,
}

/// The link as the module has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Status {
    /// USB mode, or nothing selected yet.
    #[default]
    Off,
    Connecting,
    Pairing,
    Linked,
    Lost,
}

pub struct Radio {
    cond: Conditions,
    /// Which slots know a host: 2.4G, then Bluetooth 1 to 5.
    paired: [bool; 6],
    selected: Option<u8>,
    status: Status,
    /// When link up is due.
    link_at: Option<u64>,
    pair_until: u64,
    /// Lock lights of the computer, bit 0 Num, 1 Caps, 2 Scroll.
    lights: u8,
    rng: u64,
    /// Frames for the MCU and when they are due.
    out: Vec<(u64, Vec<u8>)>,
    name: Vec<u8>,
    battery: Option<u8>,
    /// What the computer got, by dongle interface 0 to 2.
    reports: [VecDeque<Vec<u8>>; 3],
    /// Config replies on their way to the computer.
    replies: VecDeque<(u64, [u8; 32])>,
    /// Frames the MCU sent, without its ACKs, and the cycle each one ended.
    pub(crate) log: Vec<Vec<u8>>,
    log_at: Vec<u64>,
}

impl Default for Radio {
    fn default() -> Self {
        Self {
            cond: Conditions::default(),
            // Assumed: a keyboard in use, every slot already paired.
            paired: [true; 6],
            selected: None,
            status: Status::Off,
            link_at: None,
            pair_until: 0,
            lights: 0,
            rng: seeded(0),
            out: Vec::new(),
            name: Vec::new(),
            battery: None,
            reports: Default::default(),
            replies: VecDeque::new(),
            log: Vec::new(),
            log_at: Vec::new(),
        }
    }
}

fn seeded(seed: u64) -> u64 {
    // Xorshift must not start at zero.
    seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1
}

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0, |s, x| s.wrapping_add(*x))
}

fn keep<T>(q: &mut VecDeque<T>, v: T) {
    q.push_back(v);
    if q.len() > KEPT {
        q.pop_front();
    }
}

impl Radio {
    /// After the keyboard was off: pairings and surroundings stay.
    pub(crate) fn restarted(self) -> Self {
        Self {
            cond: self.cond,
            paired: self.paired,
            lights: self.lights,
            rng: self.rng,
            ..Self::default()
        }
    }

    fn reachable(&self) -> bool {
        let c = self.cond;
        !(c.out_of_range || c.host_off || c.dongle_unplugged && self.selected == Some(DONGLE))
    }

    fn can_link(&self) -> bool {
        let Some(s) = self.selected else {
            return false;
        };
        let known = match self.status {
            Status::Pairing => !self.cond.refuse_pairing,
            _ => self.paired[usize::from(s)],
        };
        known && !self.cond.silent && !self.cond.never_links && self.reachable()
    }

    fn lose(&mut self) -> bool {
        if self.cond.loss_percent == 0 {
            return false;
        }
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng % 100 < u64::from(self.cond.loss_percent)
    }

    fn send(&mut self, due: u64, f: Vec<u8>) {
        self.out.push((due, f));
    }

    fn notice(&mut self, now: u64, t: u8, code: u8) {
        self.send(now, vec![t, code, t.wrapping_add(code)]);
    }

    /// A frame from the microcontroller.
    pub(crate) fn mcu_frame(&mut self, now: u64, f: Vec<u8>) {
        if f == ACK || f.is_empty() {
            return;
        }
        self.log.push(f.clone());
        self.log_at.push(now);
        if self.log.len() > KEPT {
            self.log.remove(0);
            self.log_at.remove(0);
        }
        let len = f.len();
        // Assumed: a module drops a frame with a bad sum without a word.
        if self.cond.silent || len < 3 || sum(&f[..len - 1]) != f[len - 1] {
            return;
        }
        // Assumed: config replies are not ACKed. The MCU never repeats them.
        if f[0] == 0x91 {
            self.config_reply(now, &f);
            return;
        }
        let late = u64::from(self.cond.ack_delay_ms) * MS;
        self.send(now + ACK_AFTER + late, ACK.to_vec());
        match (f[0], len) {
            (0xA6, 3) => self.command(now, f[1]),
            (0xA7, 3) => self.battery = Some(f[1]),
            (0xA9, _) => self.name = f.get(2..len - 1).unwrap_or_default().to_vec(),
            // Which interface carries what: 2 for the vendor report is seen
            // on the owner's dongle, the rest is assumed from its interfaces.
            (0xA1, 10) => self.report(0, f[1..9].to_vec()),
            (0xA2, 16) => {
                // The 15th byte of the bitmap is never sent.
                let mut r = vec![1; 16];
                r[1..15].copy_from_slice(&f[1..15]);
                r[15] = 0;
                self.report(1, r);
            }
            (0xA8, 7) => self.report(1, vec![6, f[1], f[2], f[3], f[4]]),
            (0xA3, 4) => self.report(2, vec![3, f[1], f[2]]),
            (0xA4, 3) => self.report(2, vec![2, f[1]]),
            (0xAB, 5) => self.report(2, vec![5, f[1], f[2], f[3]]),
            _ => {}
        }
    }

    fn report(&mut self, interface: usize, r: Vec<u8>) {
        if self.status == Status::Linked && !self.lose() {
            keep(&mut self.reports[interface], r);
        }
    }

    fn command(&mut self, now: u64, code: u8) {
        match code {
            0x11 => {
                self.selected = None;
                self.status = Status::Off;
                self.link_at = None;
                self.replies.clear();
            }
            0x30..=0x35 => {
                let slot = code - 0x30;
                if self.selected != Some(slot) || self.status == Status::Pairing {
                    self.selected = Some(slot);
                    self.status = Status::Connecting;
                    self.link_at = None;
                }
                // Assumed: an answer to every mode command, linked or not,
                // or the MCU's "Linking" screen would fail.
                if self.can_link() {
                    self.link_at.get_or_insert(now + LINK_AFTER);
                }
            }
            0x51 if self.selected.is_some() && self.status != Status::Pairing => {
                self.status = Status::Pairing;
                self.pair_until = now + PAIR_WINDOW;
                self.notice(now + ACK_AFTER, 0x5B, 0x31);
                self.link_at = self.can_link().then_some(now + PAIR_AFTER);
            }
            0x00 if self.status == Status::Lost && self.can_link() => {
                self.link_at.get_or_insert(now + RECONNECT_AFTER);
            }
            // 0x55, about to sleep: assumed that the link stays.
            _ => {}
        }
    }

    /// Does what is due by now.
    pub(crate) fn tick(&mut self, now: u64) {
        if self.link_at.is_some_and(|t| now >= t) {
            self.link_at = None;
            let late = self.status == Status::Pairing && now > self.pair_until;
            if let (true, false, Some(s)) = (self.can_link(), late, self.selected) {
                self.paired[usize::from(s)] = true;
                self.status = Status::Linked;
                self.notice(now, 0x5B, 0x32);
                self.notice(now, 0x5A, self.lights);
            }
        }
    }

    /// The next frame for the MCU, if one is due.
    pub(crate) fn take_due(&mut self, now: u64) -> Option<Vec<u8>> {
        let (i, _) = self.out.iter().enumerate().min_by_key(|(_, f)| f.0)?;
        (self.out[i].0 <= now).then(|| self.out.remove(i).1)
    }

    pub(crate) fn next_frame(&self) -> u64 {
        self.out.iter().map(|f| f.0).min().unwrap_or(u64::MAX)
    }

    pub(crate) fn next_timer(&self) -> u64 {
        self.link_at.unwrap_or(u64::MAX)
    }

    fn set_conditions(&mut self, now: u64, c: Conditions) {
        if c.seed != self.cond.seed {
            self.rng = seeded(c.seed);
        }
        self.cond = c;
        if c.silent {
            self.out.clear();
            self.link_at = None;
            return;
        }
        match self.status {
            Status::Off => {}
            Status::Linked => {
                if !self.reachable() {
                    self.status = Status::Lost;
                    self.link_at = None;
                    self.notice(now, 0x5B, 0x33);
                }
            }
            s => {
                if !self.can_link() {
                    self.link_at = None;
                } else {
                    // Assumed: the module reconnects by itself.
                    let after = if s == Status::Pairing {
                        PAIR_AFTER
                    } else {
                        RECONNECT_AFTER
                    };
                    self.link_at.get_or_insert(now + after);
                }
            }
        }
    }

    /// A config frame from the computer to the dongle.
    fn dongle_write(&mut self, now: u64, data: &[u8]) -> Result<()> {
        // With or without the report id in front.
        let f = match data {
            [0, f @ ..] if f.len() == 32 => f,
            f if f.len() == 32 => f,
            _ => return Err(Error::Io(format!("{} bytes to the dongle", data.len()))),
        };
        if self.cond.dongle_unplugged {
            return Err(Error::Io("the dongle is unplugged".into()));
        }
        // Without a link it goes nowhere, and nothing says so.
        if self.selected == Some(DONGLE) && self.status == Status::Linked && !self.lose() {
            let mut u = vec![0x81];
            u.extend_from_slice(f);
            u.push(sum(&u));
            self.send(now + AIR, u);
        }
        Ok(())
    }

    fn config_reply(&mut self, now: u64, f: &[u8]) {
        let linked = self.selected == Some(DONGLE) && self.status == Status::Linked;
        let Some(r) = f.get(1..33).and_then(|r| <[u8; 32]>::try_from(r).ok()) else {
            return;
        };
        if linked && !self.lose() {
            let late = u64::from(self.cond.reply_delay_ms) * MS;
            keep(&mut self.replies, (now + AIR + late, r));
        }
    }
}

impl Emu {
    /// Changes what goes wrong on the radio side.
    pub fn set_radio_conditions(&mut self, c: Conditions) {
        let now = self.board.now;
        self.board.radio.set_conditions(now, c);
        self.board.next = 0;
    }

    pub fn radio_conditions(&self) -> Conditions {
        self.board.radio.cond
    }

    /// The slot the keyboard selected (0 is 2.4G, 1 to 5 Bluetooth) and how
    /// its link stands.
    pub fn radio_status(&self) -> (Option<u8>, Status) {
        (self.board.radio.selected, self.board.radio.status)
    }

    /// Whether a slot knows a host.
    pub fn radio_paired(&self, slot: u8) -> bool {
        self.board.radio.paired.get(usize::from(slot)) == Some(&true)
    }

    /// Gives a slot a host, or makes it forget: then it links only after
    /// pairing.
    pub fn set_radio_paired(&mut self, slot: u8, paired: bool) {
        if let Some(p) = self.board.radio.paired.get_mut(usize::from(slot)) {
            *p = paired;
        }
    }

    /// The lock lights as the computer on the radio side sets them.
    pub fn set_radio_lights(&mut self, bits: u8) {
        let now = self.board.now;
        let r = &mut self.board.radio;
        r.lights = bits & 7;
        if r.status == Status::Linked && !r.cond.silent {
            r.notice(now, 0x5A, r.lights);
        }
        self.board.next = 0;
    }

    /// The next input report the computer got over the radio. Interface 0 is
    /// the boot keyboard, 1 the bitmap keyboard and mouse, 2 media, system
    /// and vendor reports; report ids as over USB.
    pub fn take_radio_report(&mut self, interface: usize) -> Option<Vec<u8>> {
        self.board.radio.reports.get_mut(interface)?.pop_front()
    }

    /// The name the keyboard gave the module.
    pub fn radio_name(&self) -> &[u8] {
        &self.board.radio.name
    }

    /// The battery percent the module was last told.
    pub fn radio_battery(&self) -> Option<u8> {
        self.board.radio.battery
    }

    /// When each of [`Self::radio_frames`] ended, in microseconds since
    /// power-on.
    pub fn radio_frame_times(&self) -> Vec<u64> {
        let us = HZ / 1_000_000;
        self.board.radio.log_at.iter().map(|t| t / us).collect()
    }

    /// Sends a 32-byte config frame (or 33 with report id 0) to the dongle.
    pub fn dongle_write(&mut self, frame: &[u8]) -> Result<()> {
        let now = self.board.now;
        self.board.radio.dongle_write(now, frame)?;
        self.board.next = 0;
        Ok(())
    }

    /// The next config reply that has reached the computer.
    pub fn dongle_read(&mut self) -> Option<[u8; 32]> {
        let r = &mut self.board.radio.replies;
        if r.front()?.0 > self.board.now {
            return None;
        }
        r.pop_front().map(|(_, f)| f)
    }
}

/// One interface of the emulated dongle. As with the real one,
/// `send_output` is a HID write and `read_input` a read with a timeout.
pub struct DongleInterface(Emulator, usize);

impl Emulator {
    /// The dongle's config interface (the real one's `MI_03`): 33-byte
    /// writes, 32-byte replies. Whoever runs the keyboard must keep running
    /// it, and it must be linked in 2.4G mode to answer.
    pub fn open_dongle(&self) -> Box<dyn Transport> {
        Box::new(DongleInterface(self.clone(), 3))
    }

    /// The dongle's input interfaces 0 to 2, see [`Emu::take_radio_report`].
    pub fn open_dongle_input(&self, interface: usize) -> Box<dyn Transport> {
        Box::new(DongleInterface(self.clone(), interface.min(2)))
    }
}

impl Transport for DongleInterface {
    fn send_feature(&mut self, _: &Packet) -> Result<()> {
        Err(Error::Io("the dongle has no feature reports".into()))
    }

    fn receive_feature(&mut self) -> Result<Packet> {
        Err(Error::Io("the dongle has no feature reports".into()))
    }

    fn send_output(&mut self, data: &[u8]) -> Result<()> {
        if self.1 != 3 {
            return Err(Error::Io("an input interface".into()));
        }
        self.0.lock().dongle_write(data)
    }

    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let until = Instant::now() + timeout;
        loop {
            {
                let mut e = self.0.lock();
                let got = match self.1 {
                    3 => e.dongle_read().map(|r| r.to_vec()),
                    i => e.take_radio_report(i),
                };
                if got.is_some() {
                    return Ok(got);
                }
                if e.radio_conditions().dongle_unplugged {
                    return Err(Error::Io("the dongle is unplugged".into()));
                }
                if e.stopped().is_some() {
                    return Err(Error::Io("the emulator stopped".into()));
                }
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    }
}
