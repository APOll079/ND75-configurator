//! ARMv6-M (Cortex-M0) interpreter: Thumb instructions, nested exceptions
//! with priorities, and the cycle counts of the M0 manual (no flash wait
//! states: the chip's manual gives no figure).

/// Memory and devices as the processor sees them.
pub trait Bus {
    /// An instruction halfword. `None` outside memory.
    fn fetch(&self, addr: u32) -> Option<u16>;
    fn read(&mut self, addr: u32, size: u32) -> Option<u32>;
    fn write(&mut self, addr: u32, size: u32, value: u32) -> Option<()>;
    /// The instruction about to access peripheral space.
    fn io_from(&mut self, _pc: u32) {}
    /// The pending and enabled exception that comes first, and its priority.
    fn pending(&self) -> Option<(u32, i32)> {
        None
    }
    /// The processor takes this pending exception.
    fn acknowledge(&mut self, _num: u32) {}
    /// Lower comes first. NMI and HardFault are fixed below 0.
    fn priority(&self, num: u32) -> i32 {
        match num {
            NMI => -2,
            HARD_FAULT => -1,
            _ => 0,
        }
    }
    /// The number of the exception now being handled.
    fn now_handling(&mut self, _ipsr: u32) {}
    /// Sleep when a handler returns to the main program (SCR.SLEEPONEXIT).
    fn sleep_on_exit(&self) -> bool {
        false
    }
}

pub const NMI: u32 = 2;
pub const HARD_FAULT: u32 = 3;
pub const SVCALL: u32 = 11;
pub const PENDSV: u32 = 14;
pub const SYSTICK: u32 = 15;

/// Priority of the main program: everything can interrupt it.
const THREAD: i32 = 256;
/// Cycles to enter or leave an exception (Cortex-M0 TRM: 16).
const ENTRY: u32 = 16;
/// Cycles from one handler straight into the next. Assumed: ARM gives no
/// figure for the M0; this is the Cortex-M3's.
const TAIL_CHAIN: u32 = 6;
/// The M0 is built with a 1 or a 32 cycle multiplier. Assumed: the fast one.
const MUL_CYCLES: u32 = 1;
/// Branches kept for a fault report.
const TRAIL: usize = 16;

/// Why the processor could not go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub pc: u32,
    pub what: String,
    /// The registers at that moment.
    pub r: [u32; 16],
    /// The last branches, calls and interrupts before it, oldest first, as
    /// (from, to).
    pub trail: Vec<(u32, u32)>,
}

#[derive(Clone, Default)]
pub struct Cpu {
    pub r: [u32; 16],
    n: bool,
    z: bool,
    c: bool,
    v: bool,
    pub primask: bool,
    /// Number of the exception being handled; 0 in the main program.
    pub ipsr: u32,
    /// WFI was executed and nothing has woken the processor yet.
    pub waiting: bool,
    /// A fault it could not handle: it does nothing until reset.
    pub locked: bool,
    /// Exceptions entered and not yet returned from, one bit each.
    active: u64,
    /// The stack pointer not in `r[13]`.
    other_sp: u32,
    /// CONTROL.SPSEL: `r[13]` is the process stack.
    process_stack: bool,
    /// The event register of WFE and SEV.
    event: bool,
    trail: [(u32, u32); TRAIL],
    trail_at: usize,
}

fn sext(v: u32, bits: u32) -> u32 {
    let s = 32 - bits;
    (((v << s) as i32) >> s) as u32
}

impl Cpu {
    pub fn reset(&mut self, sp: u32, pc: u32) {
        *self = Self::default();
        self.r[13] = sp & !3;
        self.r[15] = pc & !1;
        self.r[14] = u32::MAX;
    }

    fn xpsr(&self) -> u32 {
        (self.n as u32) << 31
            | (self.z as u32) << 30
            | (self.c as u32) << 29
            | (self.v as u32) << 28
            | 1 << 24
            | self.ipsr
    }

    #[inline(always)]
    fn set_flags(&mut self, v: u32) {
        self.n = v >> 31 & 1 != 0;
        self.z = v >> 30 & 1 != 0;
        self.c = v >> 29 & 1 != 0;
        self.v = v >> 28 & 1 != 0;
    }

    #[inline(always)]
    fn nz(&mut self, v: u32) -> u32 {
        self.n = v >> 31 != 0;
        self.z = v == 0;
        v
    }

    #[inline(always)]
    fn add(&mut self, a: u32, b: u32, carry: bool) -> u32 {
        let (s, c1) = a.overflowing_add(b);
        let (s, c2) = s.overflowing_add(carry as u32);
        self.c = c1 || c2;
        self.v = (!(a ^ b) & (a ^ s)) >> 31 != 0;
        self.nz(s)
    }

    #[inline(always)]
    fn shift(&mut self, op: u32, v: u32, by: u32) -> u32 {
        let r = match (op, by) {
            (_, 0) => v,
            (0, 1..=31) => {
                self.c = v >> (32 - by) & 1 != 0;
                v << by
            }
            (0, _) => {
                self.c = by == 32 && v & 1 != 0;
                0
            }
            (1, 1..=31) => {
                self.c = v >> (by - 1) & 1 != 0;
                v >> by
            }
            (1, _) => {
                self.c = by == 32 && v >> 31 != 0;
                0
            }
            (2, 1..=31) => {
                self.c = v >> (by - 1) & 1 != 0;
                ((v as i32) >> by) as u32
            }
            (2, _) => {
                self.c = v >> 31 != 0;
                ((v as i32) >> 31) as u32
            }
            _ => {
                let r = v.rotate_right(by & 31);
                self.c = r >> 31 != 0;
                r
            }
        };
        self.nz(r)
    }

    #[inline(always)]
    fn cond(&self, c: u32) -> bool {
        let r = match c >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => !self.z && self.n == self.v,
            _ => true,
        };
        r ^ (c & 1 != 0)
    }

    fn went(&mut self, from: u32, to: u32) {
        self.trail[self.trail_at % TRAIL] = (from, to);
        self.trail_at = self.trail_at.wrapping_add(1);
    }

    /// The priority of what runs now, PRIMASK not counted.
    fn active_priority<B: Bus>(&self, bus: &B) -> i32 {
        let mut p = THREAD;
        let mut a = self.active;
        while a != 0 {
            p = p.min(bus.priority(a.trailing_zeros()));
            a &= a - 1;
        }
        p
    }

    /// What an exception must be below to be taken now.
    fn priority<B: Bus>(&self, bus: &B) -> i32 {
        let p = self.active_priority(bus);
        if self.primask {
            p.min(0)
        } else {
            p
        }
    }

    /// Takes the pending exception if it may, and returns the cycles used.
    /// PRIMASK holds it back but it still ends a WFI.
    pub fn take_exception<B: Bus>(&mut self, bus: &mut B) -> Result<u32, Fault> {
        let Some((num, p)) = bus.pending() else {
            return Ok(0);
        };
        if self.locked || p >= self.active_priority(bus) {
            return Ok(0);
        }
        self.waiting = false;
        if p >= self.priority(bus) {
            return Ok(0);
        }
        bus.acknowledge(num);
        self.exception(bus, num)
    }

    /// Handles a fault as the chip does, by entering HardFault. An error
    /// means it can't: the processor locks up.
    pub fn hard_fault<B: Bus>(&mut self, bus: &mut B) -> Result<u32, Fault> {
        if self.active_priority(bus) <= bus.priority(HARD_FAULT) {
            return Err(self.fault("fault while handling a fault"));
        }
        self.exception(bus, HARD_FAULT)
    }

    /// Enter exception `num`. The caller has checked that it may be taken.
    pub fn exception<B: Bus>(&mut self, bus: &mut B, num: u32) -> Result<u32, Fault> {
        self.waiting = false;
        let pad = self.r[13] & 4;
        let sp = self.r[13].wrapping_sub(32) & !7;
        let frame = [
            self.r[0],
            self.r[1],
            self.r[2],
            self.r[3],
            self.r[12],
            self.r[14],
            self.r[15],
            self.xpsr() | pad << 7,
        ];
        for (i, v) in frame.into_iter().enumerate() {
            self.store(bus, sp.wrapping_add(4 * i as u32), 4, v)?;
        }
        self.r[13] = sp;
        self.r[14] = if self.ipsr != 0 {
            0xFFFF_FFF1
        } else if self.process_stack {
            0xFFFF_FFFD
        } else {
            0xFFFF_FFF9
        };
        self.use_stack(false);
        self.vector(bus, num)?;
        Ok(ENTRY)
    }

    fn vector<B: Bus>(&mut self, bus: &mut B, num: u32) -> Result<(), Fault> {
        let to = self.load(bus, num * 4, 4)?;
        if to & 1 == 0 {
            return Err(self.fault(format!("vector {num} is not a Thumb address: {to:08X}")));
        }
        self.went(self.r[15], to & !1);
        self.r[15] = to & !1;
        self.ipsr = num;
        self.active |= 1 << num;
        self.event = true;
        bus.now_handling(num);
        Ok(())
    }

    fn use_stack(&mut self, process: bool) {
        if self.process_stack != process {
            std::mem::swap(&mut self.r[13], &mut self.other_sp);
            self.process_stack = process;
        }
    }

    #[inline(never)]
    fn exception_return<B: Bus>(&mut self, bus: &mut B, lr: u32) -> Result<u32, Fault> {
        if !matches!(lr, 0xFFFF_FFF1 | 0xFFFF_FFF9 | 0xFFFF_FFFD) {
            return Err(self.fault(format!("bad exception return {lr:08X}")));
        }
        self.active &= !(1 << self.ipsr);
        self.event = true;
        // Another one waits that comes before what is underneath: straight in.
        if let Some((num, p)) = bus.pending() {
            if p < self.priority(bus) {
                bus.acknowledge(num);
                self.r[14] = lr;
                self.vector(bus, num)?;
                return Ok(TAIL_CHAIN);
            }
        }
        let from = self.r[15];
        self.use_stack(lr == 0xFFFF_FFFD);
        let sp = self.r[13];
        let mut f = [0; 8];
        for (i, v) in f.iter_mut().enumerate() {
            *v = self.load(bus, sp.wrapping_add(4 * i as u32), 4)?;
        }
        self.r[..4].copy_from_slice(&f[..4]);
        self.r[12] = f[4];
        self.r[14] = f[5];
        self.r[15] = f[6] & !1;
        self.set_flags(f[7]);
        self.ipsr = f[7] & 0x3F;
        self.r[13] = sp.wrapping_add(32 + (f[7] >> 7 & 4));
        self.went(from, self.r[15]);
        bus.now_handling(self.ipsr);
        if self.ipsr == 0 && bus.sleep_on_exit() {
            self.waiting = true;
        }
        Ok(ENTRY)
    }

    fn msr(&mut self, sysm: u32, v: u32) {
        match sysm {
            0..=3 => self.set_flags(v),
            // MSP and PSP, whichever is in r[13].
            8 | 9 => {
                if self.process_stack == (sysm == 9) {
                    self.r[13] = v & !3;
                } else {
                    self.other_sp = v & !3;
                }
            }
            16 => self.primask = v & 1 != 0,
            20 if self.ipsr == 0 => self.use_stack(v & 2 != 0),
            _ => {}
        }
    }

    fn mrs(&self, sysm: u32) -> u32 {
        match sysm {
            // APSR, with IPSR if the low bit is set. EPSR reads as zero.
            0..=7 => {
                let apsr = if sysm & 4 == 0 {
                    self.xpsr() & 0xF000_0000
                } else {
                    0
                };
                apsr | if sysm & 1 != 0 { self.ipsr } else { 0 }
            }
            8 | 9 => {
                if self.process_stack == (sysm == 9) {
                    self.r[13]
                } else {
                    self.other_sp
                }
            }
            16 => self.primask as u32,
            20 => (self.process_stack as u32) << 1,
            _ => 0,
        }
    }

    #[cold]
    fn fault(&self, what: impl Into<String>) -> Fault {
        let n = self.trail_at.min(TRAIL);
        Fault {
            pc: self.r[15],
            what: what.into(),
            r: self.r,
            trail: (self.trail_at - n..self.trail_at)
                .map(|i| self.trail[i % TRAIL])
                .collect(),
        }
    }

    #[inline(always)]
    fn load<B: Bus>(&self, bus: &mut B, a: u32, size: u32) -> Result<u32, Fault> {
        if a >= 0x4000_0000 {
            bus.io_from(self.r[15]);
        }
        if a & (size - 1) != 0 {
            return Err(self.fault(format!("unaligned read at {a:08X}")));
        }
        bus.read(a, size)
            .ok_or_else(|| self.fault(format!("read at {a:08X}")))
    }

    #[inline(always)]
    fn store<B: Bus>(&self, bus: &mut B, a: u32, size: u32, v: u32) -> Result<(), Fault> {
        if a >= 0x4000_0000 {
            bus.io_from(self.r[15]);
        }
        if a & (size - 1) != 0 {
            return Err(self.fault(format!("unaligned write at {a:08X}")));
        }
        bus.write(a, size, v)
            .ok_or_else(|| self.fault(format!("write at {a:08X}")))
    }

    /// Runs one instruction and returns its cycles.
    #[inline(always)]
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Result<u32, Fault> {
        let pc = self.r[15];
        let op = u32::from(bus.fetch(pc).ok_or_else(|| self.fault("no code here"))?);
        let next = pc + 2;
        let lo = |s: u32| (op >> s & 7) as usize;
        let mut to = next;
        let mut cyc = 1;
        match op >> 12 {
            0 | 1 => {
                let (rd, rs) = (lo(0), lo(3));
                let kind = op >> 11 & 3;
                if op >> 12 == 0 || kind != 3 {
                    let n = op >> 6 & 31;
                    let by = if n == 0 && kind != 0 { 32 } else { n };
                    self.r[rd] = self.shift(kind, self.r[rs], by);
                } else {
                    let b = if op >> 10 & 1 != 0 {
                        op >> 6 & 7
                    } else {
                        self.r[lo(6)]
                    };
                    self.r[rd] = if op >> 9 & 1 != 0 {
                        self.add(self.r[rs], !b, true)
                    } else {
                        self.add(self.r[rs], b, false)
                    };
                }
            }
            2 | 3 => {
                let (rd, imm) = (lo(8), op & 0xFF);
                match op >> 11 & 3 {
                    0 => self.r[rd] = self.nz(imm),
                    1 => {
                        self.add(self.r[rd], !imm, true);
                    }
                    2 => self.r[rd] = self.add(self.r[rd], imm, false),
                    _ => self.r[rd] = self.add(self.r[rd], !imm, true),
                }
            }
            4 if op >> 10 == 0x10 => {
                let (rd, rs) = (lo(0), lo(3));
                let (a, b) = (self.r[rd], self.r[rs]);
                let by = b & 0xFF;
                match op >> 6 & 15 {
                    0 => self.r[rd] = self.nz(a & b),
                    1 => self.r[rd] = self.nz(a ^ b),
                    2 => self.r[rd] = self.shift(0, a, by),
                    3 => self.r[rd] = self.shift(1, a, by),
                    4 => self.r[rd] = self.shift(2, a, by),
                    5 => self.r[rd] = self.add(a, b, self.c),
                    6 => self.r[rd] = self.add(a, !b, self.c),
                    7 => self.r[rd] = self.shift(3, a, by),
                    8 => {
                        self.nz(a & b);
                    }
                    9 => self.r[rd] = self.add(!b, 0, true),
                    10 => {
                        self.add(a, !b, true);
                    }
                    11 => {
                        self.add(a, b, false);
                    }
                    12 => self.r[rd] = self.nz(a | b),
                    13 => {
                        self.r[rd] = self.nz(a.wrapping_mul(b));
                        cyc = MUL_CYCLES;
                    }
                    14 => self.r[rd] = self.nz(a & !b),
                    _ => self.r[rd] = self.nz(!b),
                }
            }
            4 if op >> 10 == 0x11 => {
                let rd = (op & 7 | op >> 4 & 8) as usize;
                let rm = (op >> 3 & 15) as usize;
                let get = |s: &Self, i: usize| if i == 15 { pc + 4 } else { s.r[i] };
                let (a, b) = (get(self, rd), get(self, rm));
                match op >> 8 & 3 {
                    1 => {
                        self.add(a, !b, true);
                    }
                    3 => {
                        cyc = 3;
                        if op >> 7 & 1 != 0 {
                            self.r[14] = next | 1;
                        } else if b >= 0xF000_0000 && self.ipsr != 0 {
                            return self.exception_return(bus, b);
                        }
                        if b & 1 == 0 {
                            return Err(self.fault(format!("branch to ARM code at {b:08X}")));
                        }
                        to = b & !1;
                        self.went(pc, to);
                    }
                    k => {
                        let v = if k == 0 { a.wrapping_add(b) } else { b };
                        if rd == 15 {
                            to = v & !1;
                            cyc = 3;
                            self.went(pc, to);
                        } else {
                            self.r[rd] = if rd == 13 { v & !3 } else { v };
                        }
                    }
                }
            }
            4 => {
                cyc = 2;
                self.r[lo(8)] = self.load(bus, ((pc + 4) & !3) + (op & 0xFF) * 4, 4)?;
            }
            5 => {
                cyc = 2;
                let a = self.r[lo(3)].wrapping_add(self.r[lo(6)]);
                let rd = lo(0);
                match op >> 9 & 7 {
                    0 => self.store(bus, a, 4, self.r[rd])?,
                    1 => self.store(bus, a, 2, self.r[rd])?,
                    2 => self.store(bus, a, 1, self.r[rd])?,
                    3 => self.r[rd] = sext(self.load(bus, a, 1)?, 8),
                    4 => self.r[rd] = self.load(bus, a, 4)?,
                    5 => self.r[rd] = self.load(bus, a, 2)?,
                    6 => self.r[rd] = self.load(bus, a, 1)?,
                    _ => self.r[rd] = sext(self.load(bus, a, 2)?, 16),
                }
            }
            6..=9 => {
                cyc = 2;
                let imm = op >> 6 & 31;
                let (rd, a, size) = match op >> 12 {
                    6 => (lo(0), self.r[lo(3)].wrapping_add(imm * 4), 4),
                    7 => (lo(0), self.r[lo(3)].wrapping_add(imm), 1),
                    8 => (lo(0), self.r[lo(3)].wrapping_add(imm * 2), 2),
                    _ => (lo(8), self.r[13].wrapping_add((op & 0xFF) * 4), 4),
                };
                if op >> 11 & 1 != 0 {
                    self.r[rd] = self.load(bus, a, size)?;
                } else {
                    self.store(bus, a, size, self.r[rd])?;
                }
            }
            10 => {
                let base = if op >> 11 & 1 != 0 {
                    self.r[13]
                } else {
                    (pc + 4) & !3
                };
                self.r[lo(8)] = base.wrapping_add((op & 0xFF) * 4);
            }
            11 => match op >> 8 & 15 {
                0 => {
                    let n = (op & 0x7F) * 4;
                    self.r[13] = if op >> 7 & 1 != 0 {
                        self.r[13].wrapping_sub(n)
                    } else {
                        self.r[13].wrapping_add(n)
                    };
                }
                2 => {
                    let v = self.r[lo(3)];
                    self.r[lo(0)] = match op >> 6 & 3 {
                        0 => sext(v, 16),
                        1 => sext(v, 8),
                        2 => v & 0xFFFF,
                        _ => v & 0xFF,
                    };
                }
                4 | 5 => {
                    let list = op & 0xFF | (op >> 8 & 1) << 14;
                    let n = list.count_ones();
                    let sp = self.r[13].wrapping_sub(4 * n);
                    let mut a = sp;
                    for i in (0..15).filter(|i| list >> i & 1 != 0) {
                        self.store(bus, a, 4, self.r[i])?;
                        a = a.wrapping_add(4);
                    }
                    self.r[13] = sp;
                    cyc = 1 + n;
                }
                12 | 13 => {
                    let mut a = self.r[13];
                    for i in (0..8).filter(|i| op >> i & 1 != 0) {
                        self.r[i] = self.load(bus, a, 4)?;
                        a = a.wrapping_add(4);
                    }
                    cyc = 1 + (op & 0xFF).count_ones();
                    if op >> 8 & 1 != 0 {
                        let v = self.load(bus, a, 4)?;
                        self.r[13] = a.wrapping_add(4);
                        if v >= 0xF000_0000 && self.ipsr != 0 {
                            return Ok(cyc + self.exception_return(bus, v)?);
                        }
                        if v & 1 == 0 {
                            return Err(self.fault(format!("return to ARM code at {v:08X}")));
                        }
                        to = v & !1;
                        cyc += 4;
                        self.went(pc, to);
                    } else {
                        self.r[13] = a;
                    }
                }
                6 if op & 0xFFEF == 0xB662 => self.primask = op >> 4 & 1 != 0,
                10 => {
                    let v = self.r[lo(3)];
                    self.r[lo(0)] = match op >> 6 & 3 {
                        0 => v.swap_bytes(),
                        1 => v.swap_bytes().rotate_right(16),
                        3 => sext(v.swap_bytes() >> 16, 16),
                        _ => return Err(self.fault("unknown instruction")),
                    };
                }
                14 => return Err(self.fault("BKPT with no debugger")),
                15 if op & 0xF == 0 => match op >> 4 & 0xF {
                    // WFE, WFI, SEV; NOP, YIELD and the rest do nothing.
                    2 => {
                        cyc = 2;
                        self.waiting = !std::mem::take(&mut self.event);
                    }
                    3 => {
                        cyc = 2;
                        self.waiting = true;
                    }
                    4 => self.event = true,
                    _ => {}
                },
                _ => return Err(self.fault(format!("unknown instruction {op:04X}"))),
            },
            12 => {
                let rn = lo(8);
                let mut a = self.r[rn];
                let load = op >> 11 & 1 != 0;
                for i in (0..8).filter(|i| op >> i & 1 != 0) {
                    if load {
                        self.r[i] = self.load(bus, a, 4)?;
                    } else {
                        self.store(bus, a, 4, self.r[i])?;
                    }
                    a = a.wrapping_add(4);
                }
                if !(load && op >> rn & 1 != 0) {
                    self.r[rn] = a;
                }
                cyc = 1 + (op & 0xFF).count_ones();
            }
            13 => match op >> 8 & 15 {
                14 => return Err(self.fault(format!("undefined instruction {op:04X}"))),
                15 => {
                    if bus.priority(SVCALL) >= self.priority(bus) {
                        return Err(self.fault("SVC where it cannot be taken"));
                    }
                    self.r[15] = next;
                    return self.exception(bus, SVCALL);
                }
                c => {
                    if self.cond(c) {
                        to = (pc + 4).wrapping_add(sext(op & 0xFF, 8) << 1);
                        cyc = 3;
                        self.went(pc, to);
                    }
                }
            },
            14 if op >> 11 & 1 == 0 => {
                to = (pc + 4).wrapping_add(sext(op & 0x7FF, 11) << 1);
                cyc = 3;
                self.went(pc, to);
            }
            15 if op >> 11 == 0x1E => {
                let lo16 = u32::from(bus.fetch(next).ok_or_else(|| self.fault("no code here"))?);
                to = pc + 4;
                cyc = 4;
                if lo16 & 0xD000 == 0xD000 {
                    // BL
                    let s = op >> 10 & 1;
                    let i1 = !(lo16 >> 13 ^ s) & 1;
                    let i2 = !(lo16 >> 11 ^ s) & 1;
                    let imm =
                        s << 24 | i1 << 23 | i2 << 22 | (op & 0x3FF) << 12 | (lo16 & 0x7FF) << 1;
                    self.r[14] = to | 1;
                    to = to.wrapping_add(sext(imm, 25));
                    self.went(pc, to);
                } else if op == 0xF3BF
                    && lo16 & 0xFF00 == 0x8F00
                    && (4..=6).contains(&(lo16 >> 4 & 15))
                {
                    // DSB, DMB, ISB
                } else if op == 0xF3EF && lo16 & 0xF000 == 0x8000 {
                    let rd = (lo16 >> 8 & 15) as usize;
                    self.r[rd] = self.mrs(lo16 & 0xFF);
                } else if op & 0xFFF0 == 0xF380 && lo16 & 0xFF00 == 0x8800 {
                    self.msr(lo16 & 0xFF, self.r[(op & 15) as usize]);
                } else {
                    return Err(self.fault(format!("unknown instruction {op:04X} {lo16:04X}")));
                }
            }
            _ => return Err(self.fault(format!("unknown instruction {op:04X}"))),
        }
        self.r[15] = to;
        Ok(cyc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Vec<u8>);

    impl Bus for Mem {
        fn fetch(&self, a: u32) -> Option<u16> {
            let a = a as usize;
            Some(u16::from_le_bytes([*self.0.get(a)?, *self.0.get(a + 1)?]))
        }
        fn read(&mut self, a: u32, size: u32) -> Option<u32> {
            let b = self.0.get(a as usize..(a + size) as usize)?;
            Some(b.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b)))
        }
        fn write(&mut self, a: u32, size: u32, v: u32) -> Option<()> {
            let b = self.0.get_mut(a as usize..(a + size) as usize)?;
            b.copy_from_slice(&v.to_le_bytes()[..size as usize]);
            Some(())
        }
    }

    fn run(code: &[u16], setup: impl FnOnce(&mut Cpu)) -> (Cpu, Mem) {
        let mut m = Mem(vec![0; 0x1000]);
        for (i, op) in code.iter().enumerate() {
            m.0[0x100 + 2 * i..][..2].copy_from_slice(&op.to_le_bytes());
        }
        let mut c = Cpu::default();
        c.reset(0x800, 0x100);
        setup(&mut c);
        while c.r[15] < 0x100 + 2 * code.len() as u32 {
            c.step(&mut m).unwrap();
        }
        (c, m)
    }

    #[test]
    fn arithmetic_flags() {
        // subs r0, r1, r2
        let (c, _) = run(&[0x1A88], |c| (c.r[1], c.r[2]) = (5, 7));
        assert_eq!((c.r[0], c.n, c.c, c.v), (-2i32 as u32, true, false, false));
        // adds r0, r1, r2: signed overflow
        let (c, _) = run(&[0x1888], |c| (c.r[1], c.r[2]) = (0x7FFF_FFFF, 1));
        assert_eq!((c.r[0], c.n, c.c, c.v), (0x8000_0000, true, false, true));
        // negs r0, r1 with 0 sets carry
        let (c, _) = run(&[0x4248], |_| ());
        assert!(c.z && c.c);
        // lsrs r0, r1, #32 is encoded as 0
        let (c, _) = run(&[0x0808], |c| c.r[1] = 0x8000_0000);
        assert!(c.r[0] == 0 && c.z && c.c);
    }

    #[test]
    fn calls_and_stack() {
        // bl +4 (to 0x108); nop; nop; [0x108] push {r4, lr}; pop {r4, pc}
        let mut m = Mem(vec![0; 0x1000]);
        for (i, op) in [0xF000u16, 0xF802, 0xBF00, 0xBF00, 0xB510, 0xBD10]
            .iter()
            .enumerate()
        {
            m.0[0x100 + 2 * i..][..2].copy_from_slice(&op.to_le_bytes());
        }
        let mut c = Cpu::default();
        c.reset(0x800, 0x100);
        c.step(&mut m).unwrap();
        assert_eq!((c.r[15], c.r[14]), (0x108, 0x105));
        c.step(&mut m).unwrap();
        c.step(&mut m).unwrap();
        assert_eq!((c.r[15], c.r[13]), (0x104, 0x800));
    }

    #[test]
    fn an_exception_leaves_no_trace() {
        // Vector 15 points at `bx lr`.
        let mut m = Mem(vec![0; 0x1000]);
        m.write(60, 4, 0x201).unwrap();
        m.write(0x200, 2, 0x4770).unwrap();
        for sp in [0x800, 0x7FC] {
            let mut c = Cpu::default();
            c.reset(sp, 0x100);
            c.r[0] = 42;
            c.z = true;
            let before = c.clone();
            c.exception(&mut m, 15).unwrap();
            assert_eq!((c.ipsr, c.r[15]), (15, 0x200));
            c.step(&mut m).unwrap();
            assert_eq!((c.r, c.z, c.ipsr), (before.r, true, 0));
        }
    }

    #[test]
    fn bad_addresses_are_reported() {
        let mut m = Mem(vec![0; 0x200]);
        m.write(0x100, 2, 0x6800).unwrap(); // ldr r0, [r0]
        let mut c = Cpu::default();
        c.reset(0x200, 0x100);
        c.r[0] = 0x5000;
        assert_eq!(c.step(&mut m).unwrap_err().pc, 0x100);
    }

    fn one(code: &[u16], setup: impl FnOnce(&mut Cpu)) -> Result<Cpu, Fault> {
        let mut m = Mem(vec![0; 0x1000]);
        for (i, op) in code.iter().enumerate() {
            m.0[0x100 + 2 * i..][..2].copy_from_slice(&op.to_le_bytes());
        }
        let mut c = Cpu::default();
        c.reset(0x800, 0x100);
        setup(&mut c);
        c.step(&mut m).map(|_| c)
    }

    // Found by comparing with Unicorn: these ran as BL or MSR.
    #[test]
    fn undefined_32_bit_instructions_fault() {
        for code in [
            [0xF8D5, 0xD5AD],
            [0xFA0E, 0xFA88],
            [0xFE0D, 0xDA8B],
            [0xF38A, 0x5351],
        ] {
            assert!(one(&code, |_| ()).is_err(), "{code:04X?}");
        }
    }

    #[test]
    fn mrs_apsr_leaves_out_the_exception_number() {
        // mrs r0, apsr; mrs r0, xpsr
        for (op, want) in [(0x8000u16, 0x4000_0000), (0x8003, 0x4000_000F)] {
            let c = one(&[0xF3EF, op], |c| (c.z, c.ipsr) = (true, 15)).unwrap();
            assert_eq!(c.r[0], want);
        }
    }

    #[test]
    fn a_branch_to_arm_code_faults() {
        // bx r0; blx r0; pop {pc}
        for op in [0x4700, 0x4780, 0xBD00] {
            assert!(one(&[op], |c| c.r[0] = 0x200).is_err(), "{op:04X}");
        }
    }

    #[test]
    fn a_handler_runs_on_the_main_stack_and_returns_to_the_process_stack() {
        // msr psp, r0; msr control, r1. Vector 15 points at `bx lr`.
        let mut m = Mem(vec![0; 0x1000]);
        for (i, op) in [0xF380u16, 0x8809, 0xF381, 0x8814].iter().enumerate() {
            m.write(0x100 + 2 * i as u32, 2, u32::from(*op)).unwrap();
        }
        m.write(60, 4, 0x201).unwrap();
        m.write(0x200, 2, 0x4770).unwrap();
        let mut c = Cpu::default();
        c.reset(0x800, 0x100);
        (c.r[0], c.r[1]) = (0x700, 2);
        c.step(&mut m).unwrap();
        c.step(&mut m).unwrap();
        assert_eq!(c.r[13], 0x700);
        c.exception(&mut m, 15).unwrap();
        assert_eq!((c.r[13], c.r[14]), (0x800, 0xFFFF_FFFD));
        c.step(&mut m).unwrap();
        assert_eq!((c.r[13], c.r[15], c.ipsr), (0x700, 0x108, 0));
    }
}
