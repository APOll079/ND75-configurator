//! The computer's end of the USB cable: enumerates the keyboard, carries
//! control transfers and screen data, collects its reports, suspends the bus,
//! and loses things when a [`UsbFault`] says so.
//!
//! The bits and registers are those of docs/SN32F290_MANUAL_CHECK.md 1.8, the
//! requests those the firmware answers (0x17C0 and 0x1D56).

use crate::board::{Board, HZ, IRQ_USB};
use crate::Emu;
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

const RESET: u32 = 1 << 31;
/// The bus has been idle for 3 ms. Read as set for as long as it is.
pub(crate) const SUSPEND: u32 = 1 << 30;
const RESUME: u32 = 1 << 29;
const SETUP: u32 = 1 << 23;
const EP0_IN: u32 = 1 << 22;
const EP0_OUT: u32 = 1 << 21;
const NAK: u32 = 4;
const ACK: u32 = 5;
const STALL: u32 = 7;
/// Cycles between two control transfers (2 ms).
const GAP: u64 = HZ / 500;
/// Endpoint that takes screen data.
const SCREEN_OUT: usize = 3;
/// How long a transfer may take before the computer gives up (assumed; real
/// hosts wait a few seconds).
const TRANSFER: u64 = HZ;
/// From the cable going in to the reset (USB 2.0: 100 ms to settle).
const SETTLE: u64 = HZ / 10;
/// From the reset to the first request (USB 2.0: at least 10 ms).
const AFTER_RESET: u64 = HZ / 100;
/// Idle time after which a device is suspended (USB 2.0: 3 ms).
const IDLE_SUSPEND: u64 = 3 * HZ / 1000;
/// Resume signalling and recovery (USB 2.0: 20 ms + 10 ms).
const AFTER_RESUME: u64 = 3 * HZ / 100;

/// The interface the app talks to.
const CONTROL_IFACE: u8 = 3;

/// Opcodes whose command is followed by `[8]` data packets.
const WRITES: [u8; 8] = [0x11, 0x13, 0x15, 0x17, 0x20, 0x23, 0x27, 0x28];

/// Why a transfer did not arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// The keyboard stalled it.
    Stall,
    /// The keyboard is not on the bus.
    Gone,
    /// It was lost or never finished.
    Lost,
}

type Reply = Result<Vec<u8>, Failed>;

/// One USB failure, armed with [`Emu::arm_usb_fault`]. Each happens once, in
/// the order armed: the one in front waits for a transfer it applies to.
/// Data packets are counted from 0 after a write command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbFault {
    /// The command with this opcode never reaches the keyboard.
    LoseCommand(u8),
    /// The keyboard answers the command with this opcode, but the answer is
    /// lost on the way.
    LoseReply(u8),
    /// The same for the next write command, whichever it is.
    LoseWriteReply,
    /// Data packet `n` of a write never reaches the keyboard.
    LoseData(usize),
    /// Data packet `n` of a write arrives with its first byte inverted.
    CorruptData(usize),
    /// The cable comes out instead of data packet `n`, and stays out until
    /// [`Emu::plug_cable`].
    CableOut(usize),
    /// The next transfer is held back this long (emulated time).
    Slow(Duration),
    /// Data packet `n` of a write is held back this long (emulated time).
    SlowData(usize, Duration),
}

/// One interface as the keyboard describes it.
#[derive(Clone, Debug, Default)]
pub struct UsbInterface {
    pub number: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    /// Endpoint addresses; bit 7 is towards the computer.
    pub endpoints: Vec<u8>,
    pub report_descriptor: Vec<u8>,
}

/// What the computer learnt while setting the keyboard up.
#[derive(Clone, Debug, Default)]
pub struct UsbInfo {
    pub vendor_id: u16,
    pub product_id: u16,
    /// bcdDevice.
    pub release: u16,
    pub manufacturer: String,
    pub product: String,
    /// The device and configuration descriptors as sent.
    pub device: Vec<u8>,
    pub configuration: Vec<u8>,
    pub interfaces: Vec<UsbInterface>,
    /// Requests the keyboard stalled.
    pub stalled: Vec<[u8; 8]>,
}

#[derive(Clone, Copy)]
enum Step {
    Device,
    Configuration,
    Manufacturer,
    Product,
    ReportDescriptor(usize),
    Other,
    Done,
}

struct Job {
    id: u64,
    setup: [u8; 8],
    data: Option<[u8; 64]>,
    /// Set for the requests of enumeration.
    step: Option<Step>,
    not_before: u64,
    lose_reply: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Waiting for the first answer.
    Setup,
    DataIn,
    /// The empty packet that ends a read.
    StatusOut,
    /// The empty packet that ends a write with data.
    StatusIn,
    Done,
}

#[derive(Default)]
pub struct Host {
    attached: bool,
    /// The cable is out.
    unplugged: bool,
    /// When a cable put back is noticed; power-on wait otherwise.
    attach_at: u64,
    unplugged_at: u64,
    /// The bus is idle.
    suspended: bool,
    /// The computer is to suspend the bus once it has nothing left to do.
    sleepy: bool,
    wake_allowed: bool,
    /// The lock lights the computer last set.
    lights: u8,
    jobs: VecDeque<Job>,
    now: Option<(Job, Phase, u64)>,
    got: Vec<u8>,
    next_id: u64,
    replies: HashMap<u64, Reply>,
    /// Screen packets not taken yet.
    pub out: VecDeque<[u8; 64]>,
    /// Reports per endpoint, oldest first.
    pub reports: [VecDeque<Vec<u8>>; 7],
    polled: [u64; 7],
    /// No control transfer starts before this: a computer leaves a gap, and
    /// the firmware's main loop needs it to prepare the next answer.
    free_at: u64,
    info: UsbInfo,
    enumerated: bool,
    /// The keyboard was set up at least once, so its absence is an error.
    was_there: bool,
    faults: VecDeque<UsbFault>,
    /// The opcode of the last command sent.
    command: u8,
    /// The next data packet and how many the write has.
    data_phase: Option<(usize, usize)>,
}

impl Host {
    fn control(&mut self, setup: [u8; 8], data: Option<[u8; 64]>) -> u64 {
        self.next_id += 1;
        self.jobs.push_back(Job {
            id: self.next_id,
            setup,
            data,
            step: None,
            not_before: 0,
            lose_reply: false,
        });
        self.next_id
    }

    fn enumerate(&mut self, setup: [u8; 8], step: Step) {
        self.control(setup, None);
        if let Some(j) = self.jobs.back_mut() {
            j.step = Some(step);
        }
    }

    /// Takes the front fault if `hit` says this transfer is the one.
    fn take_fault<T>(&mut self, hit: impl Fn(&UsbFault) -> Option<T>) -> Option<T> {
        let v = self.faults.front().and_then(hit)?;
        self.faults.pop_front();
        Some(v)
    }

    fn fail(&mut self, why: Failed) -> u64 {
        self.next_id += 1;
        self.replies.insert(self.next_id, Err(why));
        self.next_id
    }

    /// Whether the computer can see the keyboard.
    pub(crate) fn present(&self) -> bool {
        !self.unplugged && (self.attached || !self.was_there)
    }

    pub(crate) fn set_feature(&mut self, b: &mut Board, data: &[u8; 64]) -> u64 {
        if !self.present() {
            return self.fail(Failed::Gone);
        }
        let mut data = *data;
        // A begin starts over, whatever a failed write left behind.
        let begin = data[0] == 4 && matches!(data[1], 0x18 | 0x19) && data[2..] == [0; 62];
        if begin {
            self.data_phase = None;
        }
        let nth = self.data_phase.map(|p| p.0);
        self.data_phase = match self.data_phase {
            Some((n, of)) => (n + 1 < of).then_some((n + 1, of)),
            None => (data[0] == 4 && WRITES.contains(&data[1]) && data[8] > 0)
                .then(|| (0, usize::from(data[8]))),
        };
        if nth.is_none() && data[0] == 4 {
            self.command = data[1];
        }
        let mut wait = None;
        if let Some(n) = nth {
            if self
                .take_fault(|f| (*f == UsbFault::CableOut(n)).then_some(()))
                .is_some()
            {
                self.unplug(b);
                return self.fail(Failed::Gone);
            }
            if self
                .take_fault(|f| (*f == UsbFault::LoseData(n)).then_some(()))
                .is_some()
            {
                return self.fail(Failed::Lost);
            }
            if self
                .take_fault(|f| (*f == UsbFault::CorruptData(n)).then_some(()))
                .is_some()
            {
                data[0] ^= 0xFF;
            }
            wait = self.take_fault(|f| match f {
                UsbFault::SlowData(m, d) if *m == n => Some(*d),
                _ => None,
            });
        } else if data[0] == 4
            && self
                .take_fault(|f| (*f == UsbFault::LoseCommand(data[1])).then_some(()))
                .is_some()
        {
            self.data_phase = None;
            return self.fail(Failed::Lost);
        }
        let id = self.control([0x21, 9, 0, 3, CONTROL_IFACE, 0, 64, 0], Some(data));
        self.hold(b, wait);
        id
    }

    pub(crate) fn get_feature(&mut self, b: &mut Board) -> u64 {
        if !self.present() {
            return self.fail(Failed::Gone);
        }
        let command = self.command;
        let lose = self
            .take_fault(|f| {
                let write = *f == UsbFault::LoseWriteReply && WRITES.contains(&command);
                (write || *f == UsbFault::LoseReply(command)).then_some(())
            })
            .is_some();
        let id = self.control([0xA1, 1, 0, 3, CONTROL_IFACE, 0, 64, 0], None);
        if let Some(j) = self.jobs.back_mut() {
            j.lose_reply = lose;
        }
        self.hold(b, None);
        id
    }

    /// Applies a slow bus to the transfer just queued.
    fn hold(&mut self, b: &Board, wait: Option<Duration>) {
        let wait = wait.or_else(|| {
            self.take_fault(|f| match f {
                UsbFault::Slow(d) => Some(*d),
                _ => None,
            })
        });
        if let (Some(d), Some(j)) = (wait, self.jobs.back_mut()) {
            j.not_before = b.now + d.as_millis() as u64 * (HZ / 1000);
        }
    }

    /// The lock lights, as a computer sets them.
    pub fn set_lights(&mut self, bits: u8) -> u64 {
        self.lights = bits;
        let mut d = [0; 64];
        d[0] = bits;
        self.control([0x21, 9, 0, 2, 0, 0, 1, 0], Some(d))
    }

    pub fn reply(&mut self, id: u64) -> Option<Reply> {
        self.replies.remove(&id)
    }

    /// The keyboard has been set up and nothing is under way.
    pub fn idle(&self) -> bool {
        self.attached && self.jobs.is_empty() && self.now.is_none()
    }

    fn raise(b: &mut Board, bit: u32) {
        b.usb_status |= bit;
        b.set_pending(IRQ_USB);
    }

    fn finish(&mut self, r: Reply) {
        let Some((j, _, _)) = self.now.take() else {
            return;
        };
        let r = if j.lose_reply { Err(Failed::Lost) } else { r };
        match j.step {
            Some(s) => self.learn(s, j.setup, r),
            None => {
                self.replies.insert(j.id, r);
            }
        }
    }

    /// Takes in an answer of enumeration.
    fn learn(&mut self, step: Step, setup: [u8; 8], r: Reply) {
        let d = match r {
            Ok(d) => d,
            Err(Failed::Stall) => {
                self.info.stalled.push(setup);
                return;
            }
            Err(_) => return,
        };
        let text = |d: &[u8]| {
            let units: Vec<u16> = d
                .get(2..)
                .unwrap_or_default()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        };
        let i = &mut self.info;
        match step {
            Step::Device if d.len() >= 14 => {
                i.vendor_id = u16::from_le_bytes([d[8], d[9]]);
                i.product_id = u16::from_le_bytes([d[10], d[11]]);
                i.release = u16::from_le_bytes([d[12], d[13]]);
                i.device = d;
            }
            Step::Configuration => {
                i.interfaces = interfaces(&d);
                i.configuration = d;
                // A computer then reads each HID interface's reports.
                let numbers: Vec<u8> = i.interfaces.iter().map(|f| f.number).collect();
                for (n, number) in numbers.into_iter().enumerate() {
                    // SET_IDLE 0: report changes only.
                    self.enumerate([0x21, 0x0A, 0, 0, number, 0, 0, 0], Step::Other);
                    self.enumerate(
                        [0x81, 6, 0, 0x22, number, 0, 255, 0],
                        Step::ReportDescriptor(n),
                    );
                }
                // The boot keyboard is put in report protocol.
                self.enumerate([0x21, 0x0B, 1, 0, 0, 0, 0, 0], Step::Other);
                self.enumerate([0; 8], Step::Done);
            }
            Step::Manufacturer => i.manufacturer = text(&d),
            Step::Product => i.product = text(&d),
            Step::ReportDescriptor(n) => {
                if let Some(f) = i.interfaces.get_mut(n) {
                    f.report_descriptor = d;
                }
            }
            _ => {}
        }
    }

    /// The keyboard has gone: what was under way fails.
    fn detach(&mut self) {
        self.attached = false;
        self.enumerated = false;
        self.sleepy = false;
        self.wake_allowed = false;
        self.data_phase = None;
        if let Some((j, _, _)) = self.now.take() {
            self.replies.insert(j.id, Err(Failed::Gone));
        }
        for j in self.jobs.drain(..) {
            self.replies.insert(j.id, Err(Failed::Gone));
        }
        self.out.clear();
    }

    fn unplug(&mut self, b: &mut Board) {
        if !self.unplugged {
            self.detach();
            self.reports.iter_mut().for_each(VecDeque::clear);
            self.unplugged = true;
            self.unplugged_at = b.now;
            b.i2c.power.unplugged = true;
        }
    }

    fn plug(&mut self, b: &mut Board) {
        if self.unplugged {
            self.unplugged = false;
            self.attach_at = b.now + SETTLE;
            b.i2c.power.unplugged = false;
        }
    }

    /// The keyboard lost power: transfers under way fail, and it is set up
    /// again when it comes back. The cable stays as it is; times start over.
    pub(crate) fn power_cycled(&mut self) {
        self.detach();
        *self = Host {
            unplugged: self.unplugged,
            lights: self.lights,
            replies: std::mem::take(&mut self.replies),
            next_id: self.next_id,
            ..Host::default()
        };
    }

    fn resume(&mut self, b: &mut Board) {
        self.sleepy = false;
        if self.suspended {
            self.suspended = false;
            b.usb_suspended = false;
            self.free_at = b.now + AFTER_RESUME;
            Self::raise(b, RESUME);
            if self.wake_allowed {
                // CLEAR_FEATURE(DEVICE_REMOTE_WAKEUP), as a computer does.
                self.wake_allowed = false;
                self.control([0, 1, 1, 0, 0, 0, 0, 0], None);
            }
        }
    }

    fn suspend(&mut self, b: &mut Board) {
        self.suspended = true;
        b.usb_suspended = true;
        Self::raise(b, SUSPEND);
    }

    /// One look at the bus. The firmware is not in an interrupt.
    pub fn poll(&mut self, b: &mut Board) {
        let woke = std::mem::take(&mut b.usb_wake);
        // One event at a time, as on the wire.
        if b.usb_status & 0xFFF_FFFF != 0 || b.usb_status & RESET != 0 {
            return;
        }
        // The firmware takes itself off the bus for the radio modes.
        if self.attached && !b.usb_pull_up() {
            self.detach();
        }
        if self.unplugged {
            // Nothing drives the bus, which looks to the chip like suspend.
            if !self.suspended && b.now >= self.unplugged_at + IDLE_SUSPEND && b.usb_pull_up() {
                self.suspend(b);
            }
            return;
        }
        if !self.attached {
            // The pull-up is on.
            if b.now > (HZ / 2).max(self.attach_at) && b.usb_pull_up() {
                self.attached = true;
                self.was_there = true;
                self.suspended = false;
                b.usb_suspended = false;
                self.free_at = b.now + AFTER_RESET;
                self.info = UsbInfo::default();
                Self::raise(b, RESET);
                let get = |kind, index, lang: u16, len| {
                    let [l, h] = lang.to_le_bytes();
                    [0x80, 6, index, kind, l, h, len, 0]
                };
                self.enumerate(get(1, 0, 0, 64), Step::Device);
                self.enumerate([0, 5, 1, 0, 0, 0, 0, 0], Step::Other);
                self.enumerate(get(1, 0, 0, 18), Step::Device);
                // Device qualifier: a full-speed device stalls it.
                self.enumerate(get(6, 0, 0, 10), Step::Other);
                self.enumerate(get(2, 0, 0, 9), Step::Other);
                self.enumerate(get(3, 0, 0, 255), Step::Other);
                self.enumerate(get(3, 2, 0x409, 255), Step::Product);
                self.enumerate(get(3, 1, 0x409, 255), Step::Manufacturer);
                self.enumerate(get(2, 0, 0, 255), Step::Configuration);
                self.enumerate([0, 9, 1, 0, 0, 0, 0, 0], Step::Other);
                if self.lights != 0 {
                    self.set_lights(self.lights);
                }
            }
            return;
        }
        if self.suspended {
            // Something to send wakes the bus, and so does the keyboard if
            // it was told it may.
            if woke && self.wake_allowed || !self.jobs.is_empty() || !self.out.is_empty() {
                self.resume(b);
            }
            return;
        }
        if self.now.is_some() {
            self.control_step(b);
            return;
        }
        if self.sleepy && self.jobs.is_empty() && b.now >= self.free_at + IDLE_SUSPEND {
            self.suspend(b);
            return;
        }
        for ep in [1, 2, 4, 6] {
            let c = b.usb_ep[ep];
            if c >> 29 == ACK && b.now >= self.polled[ep] {
                let n = (c & 0x7F) as usize;
                let at = 0x40 * ep;
                self.reports[ep].push_back(b.usb_ram[at..at + n].to_vec());
                if self.reports[ep].len() > 256 {
                    self.reports[ep].pop_front();
                }
                b.usb_ep[ep] = NAK << 29;
                self.polled[ep] = b.now + HZ / 1000;
                Self::raise(b, 0x80 << ep);
                return;
            }
        }
        // One packet a millisecond on the wire: the first 4 KB of a picture
        // take longer than the screen's last redraw from the same chip.
        if b.usb_ep[SCREEN_OUT] >> 29 == ACK && b.now >= self.polled[SCREEN_OUT] {
            if let Some(p) = self.out.pop_front() {
                self.polled[SCREEN_OUT] = b.now + HZ / 1000;
                let at = 0x40 * SCREEN_OUT;
                b.usb_ram[at..at + 64].copy_from_slice(&p);
                b.usb_ep[SCREEN_OUT] = NAK << 29 | 64;
                Self::raise(b, 0x80 << SCREEN_OUT);
                return;
            }
        }
        if b.now < self.free_at || self.jobs.front().is_some_and(|j| b.now < j.not_before) {
            return;
        }
        if let Some(j) = self.jobs.pop_front() {
            if matches!(j.step, Some(Step::Done)) {
                self.enumerated = true;
                return;
            }
            b.usb_ram[..8].copy_from_slice(&j.setup);
            b.usb_ep[0] = NAK << 29;
            self.got.clear();
            self.now = Some((j, Phase::Setup, b.now + TRANSFER));
            Self::raise(b, SETUP);
        }
    }

    fn control_step(&mut self, b: &mut Board) {
        let Some((job, phase, until)) = &mut self.now else {
            return;
        };
        let c = b.usb_ep[0];
        let reads = job.setup[0] & 0x80 != 0;
        let wanted = usize::from(u16::from_le_bytes([job.setup[6], job.setup[7]]));
        match *phase {
            Phase::Done => {
                // The last interrupt has been handled.
                let got = std::mem::take(&mut self.got);
                self.free_at = b.now + GAP;
                self.finish(Ok(got));
                return;
            }
            Phase::StatusOut => {
                *phase = Phase::Done;
                b.usb_ep[0] = NAK << 29;
                Self::raise(b, EP0_OUT);
                return;
            }
            _ => {}
        }
        if c >> 29 == STALL || b.now > *until {
            let why = if c >> 29 == STALL {
                Failed::Stall
            } else {
                Failed::Lost
            };
            self.free_at = b.now + GAP;
            self.finish(Err(why));
            return;
        }
        if c >> 29 != ACK {
            return;
        }
        let n = (c & 0x7F) as usize;
        b.usb_ep[0] = NAK << 29;
        if reads {
            self.got.extend_from_slice(&b.usb_ram[..n.min(64)]);
            // A short packet or all that was asked for ends the data.
            *phase = if n < 64 || self.got.len() >= wanted {
                Phase::StatusOut
            } else {
                Phase::DataIn
            };
            self.got.truncate(wanted);
            Self::raise(b, EP0_IN);
        } else if *phase == Phase::Setup && wanted > 0 {
            if let Some(d) = &job.data {
                b.usb_ram[..64].copy_from_slice(d);
            }
            b.usb_ep[0] |= wanted as u32;
            *phase = Phase::StatusIn;
            Self::raise(b, EP0_OUT);
        } else {
            if job.setup[..3] == [0, 3, 1] {
                self.wake_allowed = true;
            }
            *phase = Phase::Done;
            Self::raise(b, EP0_IN);
        }
    }
}

/// The interfaces and their endpoints in a configuration descriptor.
fn interfaces(mut d: &[u8]) -> Vec<UsbInterface> {
    let mut all: Vec<UsbInterface> = Vec::new();
    while let Some(&len) = d.first() {
        let Some(part) = d.get(..usize::from(len)).filter(|p| p.len() >= 2) else {
            break;
        };
        match *part {
            [_, 4, number, _, _, class, subclass, protocol, ..] => all.push(UsbInterface {
                number,
                class,
                subclass,
                protocol,
                ..UsbInterface::default()
            }),
            [_, 5, address, ..] => {
                if let Some(i) = all.last_mut() {
                    i.endpoints.push(address);
                }
            }
            _ => {}
        }
        d = &d[usize::from(len)..];
    }
    all
}

/// The cable and the computer at the other end of it.
impl Emu {
    /// Pull the cable. The keyboard runs on its battery: it keeps its memory
    /// and does not restart, and sees an idle bus, as after a suspend.
    pub fn unplug_cable(&mut self) {
        self.host.unplug(&mut self.board);
    }

    /// Put the cable back. The computer resets and enumerates the keyboard
    /// again, about 0.1 s of emulated time later.
    pub fn plug_cable(&mut self) {
        self.host.plug(&mut self.board);
    }

    pub fn cable_plugged(&self) -> bool {
        !self.host.unplugged
    }

    /// The computer goes to sleep: it lets the keyboard wake it, then
    /// suspends the bus.
    pub fn suspend_computer(&mut self) {
        if self.host.attached && !self.host.sleepy && !self.host.suspended {
            // SET_FEATURE(DEVICE_REMOTE_WAKEUP).
            self.host.control([0, 3, 1, 0, 0, 0, 0, 0], None);
            self.host.sleepy = true;
        }
    }

    /// The computer wakes up again.
    pub fn resume_computer(&mut self) {
        self.host.resume(&mut self.board);
    }

    /// Whether the bus is idle: the computer sleeps or the cable is out.
    pub fn usb_suspended(&self) -> bool {
        self.host.suspended
    }

    /// What the keyboard told the computer, once enumeration is complete.
    pub fn usb_info(&self) -> Option<&UsbInfo> {
        self.host.enumerated.then_some(&self.host.info)
    }

    /// The address the firmware has taken.
    pub fn usb_address(&self) -> u8 {
        self.board.usb_address()
    }

    /// Make a USB transfer to come fail. See [`UsbFault`].
    pub fn arm_usb_fault(&mut self, fault: UsbFault) {
        self.host.faults.push_back(fault);
    }

    /// Forgets the armed faults that have not happened yet.
    pub fn clear_usb_faults(&mut self) {
        self.host.faults.clear();
    }

    /// Armed faults that have not happened yet.
    pub fn usb_faults_pending(&self) -> usize {
        self.host.faults.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::Bus;

    #[test]
    fn no_cable_no_charging() {
        let mut b = Board::new(Vec::new());
        b.i2c.power.charging = true;
        b.i2c.power.set_percent(100);
        let pins = |b: &mut Board| b.read(0x4004_6000, 4).unwrap() >> 16 & 3;
        assert_eq!(pins(&mut b), 3);
        b.i2c.power.unplugged = true;
        assert_eq!(pins(&mut b), 0);
    }

    #[test]
    fn faults_happen_once_and_in_order() {
        let mut h = Host::default();
        let mut b = Board::new(Vec::new());
        h.faults.push_back(UsbFault::LoseData(1));
        h.faults.push_back(UsbFault::LoseReply(0x11));
        let command = |op: u8| {
            let mut p = [0; 64];
            p[..2].copy_from_slice(&[4, op]);
            p[8] = 9;
            p
        };
        let lost = |h: &mut Host, id| h.reply(id) == Some(Err(Failed::Lost));
        let id = h.set_feature(&mut b, &command(0x11));
        assert!(!lost(&mut h, id));
        let id = h.set_feature(&mut b, &[1; 64]);
        assert!(!lost(&mut h, id));
        let id = h.set_feature(&mut b, &[2; 64]);
        assert!(lost(&mut h, id));
        assert_eq!(h.faults, [UsbFault::LoseReply(0x11)]);
        h.get_feature(&mut b);
        assert!(h.faults.is_empty());
    }
}
