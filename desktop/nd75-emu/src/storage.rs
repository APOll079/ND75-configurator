//! Writing the two memories takes time, and power can go while it does.

use crate::board::{FLASH, HZ};

// The processor's flash. The manual notes give the registers but no times
// (docs/SN32F290_MANUAL_CHECK.md), so these are assumed: what small Cortex-M0
// flash needs (STM32F0: 20 to 40 ms for a 1 KB page, about 53 us a halfword).
pub(crate) const PAGE_ERASE: u64 = HZ / 40; // 25 ms
pub(crate) const UNIT_PROGRAM: u64 = HZ / 10_000; // 100 us for 8 bytes

// The picture chip: typical times of the W25Q128JV datasheet. Which chip the
// board carries is not known.
pub(crate) const SECTOR_ERASE: u64 = HZ / 1000 * 45;
pub(crate) const BLOCK32_ERASE: u64 = HZ / 1000 * 120;
pub(crate) const BLOCK64_ERASE: u64 = HZ / 1000 * 150;
pub(crate) const PAGE_PROGRAM: u64 = HZ / 10_000 * 4;

/// One of the two memories that keep what is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    /// The processor's own flash: settings, keys, macros.
    Processor,
    /// The flash chip with the pictures.
    Pictures,
}

/// A power cut that is waiting: in which memory, after how many more bytes
/// erased or programmed.
pub(crate) type Armed = Option<(Memory, usize)>;

/// An erase or a program that is under way.
pub(crate) struct Op {
    at: usize,
    /// Addresses stay inside a block of this size (a power of two).
    wrap: usize,
    /// What is programmed; an erase has none.
    data: Option<Vec<u8>>,
    from: u64,
    until: u64,
    /// Bytes that get done: fewer than `len` if the power goes first.
    done: usize,
    pub cut: bool,
}

impl Op {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        armed: &mut Armed,
        memory: Memory,
        now: u64,
        time: u64,
        at: usize,
        wrap: usize,
        len: usize,
        data: Option<Vec<u8>>,
    ) -> Self {
        let (mut done, mut cut, mut until) = (len, false, now + time);
        match armed {
            Some((m, left)) if *m == memory && *left < len => {
                (done, cut, until) = (*left, true, now + time * *left as u64 / len as u64);
                *armed = None;
            }
            Some((m, left)) if *m == memory => *left -= len,
            _ => {}
        }
        Self {
            at,
            wrap,
            data,
            from: now,
            until,
            done,
            cut,
        }
    }

    pub fn until(&self) -> u64 {
        self.until
    }

    /// Done, as far as it got: the first `done` bytes, in order. A real cell
    /// that was cut off may read as anything; this is assumed.
    pub fn apply(&self, mem: &mut [u8], done: usize) {
        for i in 0..done.min(self.done) {
            let a = self.at & !(self.wrap - 1) | (self.at + i) & (self.wrap - 1);
            if let Some(m) = mem.get_mut(a) {
                *m = self.data.as_ref().map_or(0xFF, |d| *m & d[i]);
            }
        }
    }

    /// The power went: as much is done as time has passed.
    pub fn interrupt(&self, mem: &mut [u8], now: u64) {
        let whole = self.until.saturating_sub(self.from);
        let past = now.saturating_sub(self.from).min(whole);
        let done = (self.done as u64 * past).checked_div(whole);
        self.apply(mem, done.map_or(0, |d| d as usize));
    }

    pub fn finish(&self, mem: &mut [u8]) {
        self.apply(mem, self.done);
    }
}

/// The controller of the processor's flash (FMC, manual p.251-256), as the
/// firmware uses it at 0x137E0, 0x13814, 0x138A4 and 0x138FA: words written to
/// DATA are collected from ADDR on and programmed on START. While it works the
/// processor stands still: it runs from the same flash. The manual notes don't
/// say so; it is assumed, as usual for such chips.
#[derive(Default)]
pub(crate) struct Fmc {
    words: Vec<u8>,
    pub op: Option<Op>,
    /// STATUS bit 2.
    pub error: bool,
}

impl Fmc {
    /// ADDR was written: what was collected is dropped.
    pub fn address(&mut self) {
        self.words.clear();
    }

    pub fn data(&mut self, word: u32) {
        self.words.extend(word.to_le_bytes());
    }

    /// START was set, with `ctrl` as CONTROL and `at` as ADDR.
    pub fn start(&mut self, ctrl: u32, at: usize, flash: &[u8], now: u64, armed: &mut Armed) {
        let words = std::mem::take(&mut self.words);
        let new = |time, at, wrap, len, data, armed: &mut Armed| {
            Op::new(armed, Memory::Processor, now, time, at, wrap, len, data)
        };
        if ctrl & 2 != 0 {
            self.op = Some(new(PAGE_ERASE, at & !0x3FF, 0x400, 0x400, None, armed));
        } else if ctrl & 1 != 0 && !words.is_empty() {
            let at = at & !3;
            // Only erased words may be programmed (p.254). That the whole
            // start is then refused with ERR is assumed.
            let used = flash.get(at..at + words.len()).is_none_or(|old| {
                old.chunks(4)
                    .zip(words.chunks(4))
                    .any(|(o, n)| o != [0xFF; 4] && o != n)
            });
            if used {
                self.error = true;
            } else {
                let time = words.len().div_ceil(8) as u64 * UNIT_PROGRAM;
                self.op = Some(new(time, at, FLASH, words.len(), Some(words), armed));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_off_leaves_what_the_time_allowed() {
        let mut mem = vec![0; 8];
        let mut armed = None;
        let memory = Memory::Processor;
        let erase = Op::new(&mut armed, memory, 100, 80, 0, 8, 8, None);
        erase.interrupt(&mut mem, 120);
        assert_eq!(mem, [0xFF, 0xFF, 0, 0, 0, 0, 0, 0]);
        // A cut armed for 6 bytes: 4 of this one, 2 of the next.
        let mut armed = Some((memory, 6));
        let first = Op::new(&mut armed, memory, 0, 40, 0, 8, 4, Some(vec![1; 4]));
        assert!(!first.cut);
        let next = Op::new(&mut armed, memory, 40, 40, 4, 8, 4, Some(vec![2; 4]));
        assert_eq!((next.cut, next.until(), armed), (true, 60, None));
        first.finish(&mut mem);
        next.finish(&mut mem);
        assert_eq!(mem, [1, 1, 0, 0, 0, 0, 0, 0]);
    }
}
