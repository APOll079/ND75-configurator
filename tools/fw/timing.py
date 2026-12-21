#!/usr/bin/env python3
"""Cycle-model timing runs of the ND75 V1.03 firmware (offline, Unicorn).

Runs the real main loop with the two interrupts that matter for key timing
delivered on a cycle clock instead of per instruction slice:

* IRQ19 (CT16B3, `0x611C`): fires 256 timer ticks (256 x 24 = 6144 CPU cycles at
  48 MHz) after the ISR re-enabled the timer (store to TMRCTRL at `0x61CA`).
* SysTick (`0x6F68`): every 24,000 cycles.

Each executed instruction is charged Cortex-M0 cycles (ARMv6-M TRM table:
ALU 1, LDR/STR 2, PUSH/POP/LDM/STM 1+N, POP {pc} 4+N, B<cond> 1 or 3, B 3, BL 4,
BX/BLX 3, MULS 1) plus `--ws` flash wait states per 32-bit fetch and per taken
branch. Exception entry/exit: 16 + 16 cycles. Delay loops are run, not skipped.

A key is modelled at a matrix position (column 0..14, row 0..5): while it is
pressed, the row input reads high whenever the firmware is driving that column
(`[0x2000017E]`), which is what `0x388E` samples.

usage: python3 -I timing.py IMG [--ws N] [--preset P] [--col C --row R] [--trials K]
Prints slice/ISR cycle statistics, the 15-column pass period, main-loop pass time
and press-to-accept latency for the debounce preset. Needs emu.py beside it.
"""
import argparse
import os
import random
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from capstone import CS_ARCH_ARM, CS_MODE_THUMB, Cs  # noqa: E402
from unicorn import UC_HOOK_CODE  # noqa: E402
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_SP  # noqa: E402

import emu as E  # noqa: E402

HZ = 48_000_000
SLICE_TICKS_CYC = 256 * 24
SYSTICK_CYC = 24_000
EXC = 16
ROWS = [(E.P1, 14), (E.P1, 15), (E.P1, 19), (E.P3, 19), (E.P0, 19), (E.P0, 18)]


def cycle_table(img):
    md = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
    md.skipdata = True
    t = {}
    for a0, a1 in E_SEGS:
        for i in md.disasm(img[a0:a1], a0):
            m = i.mnemonic
            n = i.op_str.count(',') + 1 if '{' in i.op_str else 0
            if m == 'bl':
                c = ('f', 4)
            elif m in ('bx', 'blx'):
                c = ('f', 3)
            elif m == 'b':
                c = ('f', 3)
            elif m.startswith('b') and len(m) in (3,) and m not in ('bic',):
                c = ('c', 1)            # conditional: 1 not taken, 3 taken
            elif m == 'pop':
                c = ('f', 4 + n) if 'pc' in i.op_str else ('s', 1 + n)
            elif m in ('push', 'ldm', 'stm', 'ldmia', 'stmia'):
                c = ('s', 1 + n)
            elif m.startswith('ldr') or m.startswith('str'):
                c = ('l', 2) if '[pc' in i.op_str else ('s', 2)
            else:
                c = ('s', 1)
            t[i.address] = (c[0], c[1], i.size)
    return t


E_SEGS = [(0x194, 0x7000), (0x7800, 0x8000), (0x8C00, 0x8F80), (0xB000, 0x14390)]


class TEmu(E.Emu):
    def __init__(self, img, ws=0):
        super().__init__(img)
        self.ws = ws
        self.tab = cycle_table(img)
        self.cyc = 0
        self.prev = None
        self.stop_at = None
        self.pressed = set()
        self.marks = []           # (cycle, addr) for watched addresses
        self.watch = set()
        self.isr_cycles = []
        self.cur_isr = None
        self.timer_restart = None
        self.uc.hook_add(UC_HOOK_CODE, self.cyc_hook)

    def skip_hook(self, uc, addr, size, ud):     # override: run delays for real
        return

    # 32-bit GPIO DATA with the key-matrix row model
    def mmio_r(self, uc, off, size, base):
        a = base + off
        pb = a & ~0x1fff
        if base == 0x40000000 and pb in self.gpio and (a & 0x1fff) == 0:
            v = self.gpio[pb]
            col = uc.mem_read(0x2000017E, 1)[0]
            for r, (p, bit) in enumerate(ROWS):
                if p == pb:
                    v &= ~(1 << bit)
                    if (col, r) in self.pressed:
                        v |= 1 << bit
            return v & 0xFFFFFFFF
        if a == 0x40054014:          # UART2 LS: THRE | TEMT, never busy
            return 0x60
        return super().mmio_r(uc, off, size, base)

    def cyc_hook(self, uc, addr, size, ud):
        p = self.prev
        if p is not None:
            kind, c, sz = self.tab.get(p, ('s', 1, 2))
            if kind == 'c' and addr != p + sz:
                c = 3
            taken = addr != p + sz
            w = self.ws
            if w:
                c += w * (sz / 4)               # one 32-bit fetch per 4 bytes
                if taken:
                    c += w
                if kind == 'l':
                    c += w
            self.cyc += c
        self.prev = addr
        if addr == 0x61CA:
            self.timer_restart = self.cyc
        if addr in self.watch:
            self.marks.append((self.cyc, addr))
        if self.stop_at is not None and self.cyc >= self.stop_at:
            self.stop_at = None
            uc.emu_stop()

    def isr(self, vec):
        self.prev = None
        start = self.cyc
        self.cyc += EXC
        self.call_isr(vec, count=10_000_000)
        self.prev = None
        self.cyc += EXC
        return self.cyc - start

    def run_until(self, cyc_end):
        """Main loop with IRQ19 and SysTick on the cycle clock."""
        uc = self.uc
        next_tick = (self.cyc // SYSTICK_CYC + 1) * SYSTICK_CYC
        while self.cyc < cyc_end:
            if self.timer_restart is None:
                self.timer_restart = self.cyc
            next_irq = self.timer_restart + SLICE_TICKS_CYC
            ev = min(next_irq, next_tick, cyc_end)
            if self.cyc < ev:
                self.stop_at = ev
                pc = uc.reg_read(UC_ARM_REG_PC)
                self.prev = None
                uc.emu_start(pc | 1, 0xFFFFFFF0)
            if self.cyc >= next_irq:
                self.write_ris()
                t0 = self.cyc
                self.timer_restart = None
                d = self.isr(0x611C)
                if self.timer_restart is None:      # ISR did not restart the timer
                    self.timer_restart = self.cyc
                self.isr_cycles.append((t0, d))
            if self.cyc >= next_tick:
                self.isr(0x6F68)
                self.ticks += 1
                next_tick += SYSTICK_CYC

    def write_ris(self):
        self.regs[0x400060A8] = 1


def save_state(e, path):
    import pickle
    from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_XPSR
    regs = [UC_ARM_REG_R0 + k for k in range(13)] + [UC_ARM_REG_SP, UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_XPSR]
    st = dict(ram=bytes(e.uc.mem_read(E.SRAM_BASE, E.SRAM_SIZE)), regs=[(r, e.uc.reg_read(r)) for r in regs],
              cyc=e.cyc, tr=e.timer_restart, ticks=e.ticks, mm=e.regs, gpio=e.gpio)
    pickle.dump(st, open(path, 'wb'))


def load_state(e, path):
    import pickle
    st = pickle.load(open(path, 'rb'))
    e.uc.mem_write(E.SRAM_BASE, st['ram'])
    for r, v in st['regs']:
        e.uc.reg_write(r, v)
    e.cyc, e.timer_restart, e.ticks, e.regs, e.gpio = st['cyc'], st['tr'], st['ticks'], st['mm'], st['gpio']


def boot(e, ms):
    e.reset_boot()
    e.uc.reg_write(UC_ARM_REG_PC, e.pc0 & ~1)
    e.uc.reg_write(UC_ARM_REG_SP, e.sp0)
    e.run_until(int(ms * HZ / 1000))


def rd(e, a, n=1):
    return int.from_bytes(e.uc.mem_read(a, n), 'little')


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('image')
    ap.add_argument('--ws', type=float, default=0)
    ap.add_argument('--preset', type=int, default=2)
    ap.add_argument('--col', type=int, default=3)
    ap.add_argument('--row', type=int, default=2)
    ap.add_argument('--trials', type=int, default=6)
    ap.add_argument('--boot-ms', type=float, default=2700)
    ap.add_argument('--state', help='snapshot file: reused if present, written after boot otherwise')
    a = ap.parse_args()
    img = open(a.image, 'rb').read()
    e = TEmu(img, ws=a.ws)
    e.watch = {0x36B2, 0x3704, 0x377A, 0x7C6}
    snap = f"{a.state}" if a.state else None
    if snap and os.path.exists(snap):
        load_state(e, snap)
    else:
        boot(e, a.boot_ms)
        if snap:
            save_state(e, snap)
    print(f"booted {a.boot_ms} ms: effect id S[1]={rd(e, 0x20000145)} ledready={rd(e, 0x200000E8)} "
          f"ticks={e.ticks} slices={len(e.isr_cycles)}")
    e.uc.mem_write(0x20000051, bytes([a.preset]))
    # 200 ms window: ISR durations, slice period, scan pass period, main-loop pass
    e.marks.clear()
    e.isr_cycles.clear()
    t0 = e.cyc
    e.run_until(t0 + int(0.2 * HZ))
    tail = e.isr_cycles
    gaps = sorted(tail[k + 1][0] - tail[k][0] for k in range(len(tail) - 1))
    durs = sorted(d for _, d in tail)
    hist = {}
    for d in durs:
        hist[d // 50 * 50] = hist.get(d // 50 * 50, 0) + 1
    print(f"ISR cycles (incl. 32 entry/exit) min/median/max {durs[0]}/{durs[len(durs)//2]}/{durs[-1]}; "
          f"histogram {sorted(hist.items())}")
    print(f"slice period min/median/max {gaps[0]/48:.1f}/{gaps[len(gaps)//2]/48:.1f}/{gaps[-1]/48:.1f} us")
    clr = [c for c, ad in e.marks if ad == 0x377A]
    loop = [c for c, ad in e.marks if ad == 0x7C6]
    pp = [clr[k + 1] - clr[k] for k in range(len(clr) - 1)]
    lp = [loop[k + 1] - loop[k] for k in range(len(loop) - 1)]
    if pp:
        pp.sort()
        print(f"scan pass period (0x377A to 0x377A) n={len(pp)} min/med/max "
              f"{pp[0]/48e3:.3f}/{pp[len(pp)//2]/48e3:.3f}/{pp[-1]/48e3:.3f} ms")
    if lp:
        lp.sort()
        print(f"main-loop pass n={len(lp)} min/med/max {lp[0]/48:.0f}/{lp[len(lp)//2]/48:.0f}/{lp[-1]/48:.0f} us")
    # press latency
    rnd = random.Random(1)
    lat = []
    for k in range(a.trials):
        e.run_until(e.cyc + int(rnd.uniform(5, 15) * HZ / 1000))
        e.marks.clear()
        tp = e.cyc
        e.pressed = {(a.col, a.row)}
        e.run_until(tp + int(0.06 * HZ))
        acc = [c for c, ad in e.marks if ad == 0x36B2]
        lat.append((acc[0] - tp) / 48e3 if acc else None)
        e.pressed = set()
        e.run_until(e.cyc + int(0.06 * HZ))
    print(f"preset {a.preset}: press-to-accept (call of 0x36B2) ms:",
          ' '.join(f"{x:.2f}" if x is not None else 'none' for x in lat))


if __name__ == '__main__':
    main()
