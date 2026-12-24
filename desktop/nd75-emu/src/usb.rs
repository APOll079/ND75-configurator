//! The computer's end of the USB cable: enumerates the keyboard, carries
//! control transfers and screen data, and collects its reports.

use crate::board::{Board, HZ, IRQ_USB};
use std::collections::{HashMap, VecDeque};

const RESET: u32 = 1 << 31;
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

/// The interface the app talks to.
const CONTROL_IFACE: u8 = 3;

type Reply = Result<Vec<u8>, ()>;

struct Job {
    id: u64,
    setup: [u8; 8],
    data: Option<[u8; 64]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Setup,
    Data,
    Status,
}

#[derive(Default)]
pub struct Host {
    attached: bool,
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
}

impl Host {
    fn control(&mut self, setup: [u8; 8], data: Option<[u8; 64]>) -> u64 {
        self.next_id += 1;
        self.jobs.push_back(Job {
            id: self.next_id,
            setup,
            data,
        });
        self.next_id
    }

    pub fn set_feature(&mut self, data: &[u8; 64]) -> u64 {
        self.control([0x21, 9, 0, 3, CONTROL_IFACE, 0, 64, 0], Some(*data))
    }

    pub fn get_feature(&mut self) -> u64 {
        self.control([0xA1, 1, 0, 3, CONTROL_IFACE, 0, 64, 0], None)
    }

    /// The lock lights, as a computer sets them.
    pub fn set_lights(&mut self, bits: u8) -> u64 {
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
        if let Some((j, _, _)) = self.now.take() {
            self.replies.insert(j.id, r);
        }
    }

    /// The keyboard has gone: what was under way fails.
    fn detach(&mut self) {
        self.attached = false;
        self.finish(Err(()));
        for j in self.jobs.drain(..) {
            self.replies.insert(j.id, Err(()));
        }
        self.out.clear();
    }

    /// The keyboard lost power: transfers under way fail, and it is set up
    /// again when it comes back. Times start over.
    pub(crate) fn unplug(&mut self) {
        self.detach();
        self.reports.iter_mut().for_each(VecDeque::clear);
        self.polled = [0; 7];
        self.free_at = 0;
    }

    /// One look at the bus. The firmware is not in an interrupt.
    pub fn poll(&mut self, b: &mut Board) {
        // One event at a time, as on the wire.
        if b.usb_status & 0xFFF_FFFF != 0 || b.usb_status & RESET != 0 {
            return;
        }
        // The firmware takes itself off the bus for the radio modes.
        if self.attached && !b.usb_pull_up() {
            self.detach();
        }
        if !self.attached {
            // The pull-up is on.
            if b.now > HZ / 2 && b.usb_pull_up() {
                self.attached = true;
                Self::raise(b, RESET);
                self.control([0, 5, 1, 0, 0, 0, 0, 0], None);
                self.control([0, 9, 1, 0, 0, 0, 0, 0], None);
            }
            return;
        }
        if self.now.is_some() {
            self.control_step(b);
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
        if b.usb_ep[SCREEN_OUT] >> 29 == ACK {
            if let Some(p) = self.out.pop_front() {
                let at = 0x40 * SCREEN_OUT;
                b.usb_ram[at..at + 64].copy_from_slice(&p);
                b.usb_ep[SCREEN_OUT] = NAK << 29 | 64;
                Self::raise(b, 0x80 << SCREEN_OUT);
                return;
            }
        }
        if b.now < self.free_at {
            return;
        }
        if let Some(j) = self.jobs.pop_front() {
            b.usb_ram[..8].copy_from_slice(&j.setup);
            b.usb_ep[0] = NAK << 29;
            self.got.clear();
            self.now = Some((j, Phase::Setup, b.now + HZ));
            Self::raise(b, SETUP);
        }
    }

    fn control_step(&mut self, b: &mut Board) {
        let Some((job, phase, until)) = &mut self.now else {
            return;
        };
        let c = b.usb_ep[0];
        if c >> 29 == STALL && *phase != Phase::Status || b.now > *until {
            self.free_at = b.now + GAP;
            self.finish(Err(()));
            return;
        }
        if *phase == Phase::Status {
            // The last interrupt has been handled.
            let got = std::mem::take(&mut self.got);
            self.free_at = b.now + GAP;
            self.finish(Ok(got));
            return;
        }
        if c >> 29 != ACK {
            return;
        }
        let n = (c & 0x7F) as usize;
        let reads = job.setup[0] & 0x80 != 0;
        let wanted = usize::from(job.setup[6]);
        b.usb_ep[0] = NAK << 29;
        if *phase == Phase::Setup && !reads && wanted > 0 {
            if let Some(d) = &job.data {
                b.usb_ram[..64].copy_from_slice(d);
            }
            b.usb_ep[0] |= wanted as u32;
            *phase = Phase::Data;
            Self::raise(b, EP0_OUT);
        } else if reads && self.got.len() < wanted && n > 0 {
            self.got.extend_from_slice(&b.usb_ram[..n]);
            *phase = Phase::Data;
            Self::raise(b, EP0_IN);
        } else {
            *phase = Phase::Status;
            Self::raise(b, if reads { EP0_OUT } else { EP0_IN });
        }
    }
}
