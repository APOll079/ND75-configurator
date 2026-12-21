#!/usr/bin/env python3
"""Battery path of the V1.03 firmware with a modelled fuel gauge (offline, Unicorn).

  python3 -I battery_emu.py FW.bin [scale|init|charger|poll|all]

The firmware does not use the MCU ADC for the battery: it reads a CellWise
CW2217-style fuel gauge at I2C 0xC6/0xC7 (docs/FIRMWARE_DECODE_5.md section 2).
This script replaces the two register helpers 0x8C00 (read reg r0 into *r1,
return 0) and 0x8C8C (write *r1 to reg r0) with a register file, then calls the
real firmware routines:

  scale    0x1354C (SOC -> shown percent) and 0x4A38 (percent -> bucket 0..5)
           over the whole SOC range, the hysteresis, the VCELL (0x13228) and
           TEMP (0x13200) conversions, and the I2C-failure result.
  init     0x13500 (gauge init / profile check) against a blank and a matching
           gauge; lists every register write.
  charger  P1.17 / P1.16 levels into 0x2018 inside a running session; prints
           when the charging / full flags change.
  poll     how often the main loop reads the gauge and queues the A7 frame.

Nothing is sent anywhere; only the image is read. Times are virtual (M).
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import emu as E  # noqa: E402
from session import Session  # noqa: E402
from unicorn import UC_HOOK_CODE  # noqa: E402
from unicorn.arm_const import UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_PC, UC_ARM_REG_LR  # noqa: E402

G = 0x200021CC          # gauge block: +0 chip id, +4 mV, +8 percent, +0xC temp (0.1 C)
ERR = 0x20000204        # consecutive invalid-SOC counter (word before the profile copy 0x20000208)
R = 0x200000DC          # link block: +0x10 bucket [0xEC], +0x11 percent [0xED], +0xE A7 pending [0xEA]


class Gauge:
    def __init__(self, s, regs=None, fail=False):
        self.s, self.fail = s, fail
        self.regs = dict(regs or {})
        self.writes = []
        s.uc.hook_add(UC_HOOK_CODE, self._rd, begin=0x8C00, end=0x8C00)
        s.uc.hook_add(UC_HOOK_CODE, self._wr, begin=0x8C8C, end=0x8C8C)

    def _ret(self, uc, v):
        uc.reg_write(UC_ARM_REG_R0, v)
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

    def _rd(self, uc, a, sz, u):
        reg, buf = uc.reg_read(UC_ARM_REG_R0) & 0xFF, uc.reg_read(UC_ARM_REG_R1)
        if self.fail:
            return self._ret(uc, 1)
        uc.mem_write(buf, bytes((self.regs.get(reg, 0) & 0xFF,)))
        self._ret(uc, 0)

    def _wr(self, uc, a, sz, u):
        reg, buf = uc.reg_read(UC_ARM_REG_R0) & 0xFF, uc.reg_read(UC_ARM_REG_R1)
        v = uc.mem_read(buf, 1)[0]
        self.writes.append((reg, v))
        if self.fail:
            return self._ret(uc, 1)
        self.regs[reg] = v
        self._ret(uc, 0)


def booted(path, ms=600):
    s = Session(open(path, 'rb').read())
    s.boot()
    s.run_ms(ms)
    return s


def call(s, fn, r0=None):
    if r0 is not None:
        s.uc.reg_write(UC_ARM_REG_R0, r0)
    # call_isr restores all registers; the result is read from RAM afterwards
    s.call_isr(fn, count=5000000)


def i32(s, a):
    return struct.unpack('<i', s.b(a, 4))[0]


def shown(s, g, soc_int, soc_frac, prev):
    s.uc.mem_write(G + 8, struct.pack('<I', prev))
    s.uc.mem_write(ERR, struct.pack('<I', 0))
    g.regs[4], g.regs[5] = soc_int, soc_frac
    call(s, 0x135EE)
    pct = i32(s, G + 8)
    s.poke(R + 0x11, 0xEE)                              # force "changed" so 0x4A38 recomputes
    s.uc.reg_write(UC_ARM_REG_R0, pct & 0xFF)
    s.call_isr(0x4A38)
    return pct, s.u8(R + 0x10), s.u8(R + 0x11)


def sec_scale(path):
    s = booted(path)
    g = Gauge(s)
    print('# 1. SOC registers 4/5 -> shown percent (0x1354C) -> bucket (0x4A38)')
    print('  reg4 (SOC %), reg5 = 0, previous shown = reg4-derived (no hysteresis):')
    rows, last = [], None
    for soc in range(0, 101):
        pct, bucket, ed = shown(s, g, soc, 0, 200)        # prev far away: hysteresis cannot hold
        rows.append((soc, pct, bucket))
    for soc, pct, bucket in rows:
        if last is None or bucket != last[2] or soc in (0, 1, 5, 6, 95, 96, 100):
            print('    SOC %3d%% -> shown %3d%%, bucket %d' % (soc, pct, bucket))
        last = (soc, pct, bucket)
    print('  bucket edges in true SOC: ' + ', '.join(
        '%d from %d%%' % (b, min(sc for sc, p, bk in rows if bk == b)) for b in range(6) if any(bk == b for _, _, bk in rows)))
    print('  hysteresis: shown=50 before, new reading reg4/reg5:')
    for r4, r5 in ((48, 0), (48, 64), (48, 128), (48, 200), (49, 0), (49, 128), (47, 128)):
        pct, bucket, _ = shown(s, g, r4, r5, 50)
        raw = (r4 * 256 + r5) * 100 / 0x6000
        print('    reg4=%d reg5=%3d (exact %.2f%%) -> shown %d' % (r4, r5, raw, pct))
    print('  reg4 > 100 (invalid): previous value kept; 6th in a row re-inits the gauge')
    s.uc.mem_write(ERR, struct.pack('<I', 0))
    for n in range(7):
        g.regs[4] = 0xC8
        g.writes = []
        call(s, 0x1354C)
        print('    read %d: error count %d, gauge writes %s' % (n + 1, i32(s, ERR), g.writes[:4] + (['...'] if len(g.writes) > 4 else [])))
    print('# 2. VCELL (regs 2/3, 0x13228) and TEMP (reg 6, 0x13200)')
    for raw in (0x2F00, 0x3000, 0x3333, 0x3400, 0x3600):
        g.regs[2], g.regs[3] = raw >> 8, raw & 0xFF
        call(s, 0x135EE)
        print('    VCELL raw 0x%04X -> %d mV stored at 0x200021D0' % (raw, i32(s, G + 4)))
    for t in (0, 80, 130, 170):
        g.regs[6] = t
        call(s, 0x135EE)
        print('    TEMP reg %3d -> %d (0.1 C) stored at 0x200021D8' % (t, i32(s, G + 0xC)))
    print('# 3. gauge not answering (I2C NACK)')
    s2 = booted(path)
    Gauge(s2, fail=True)
    s2.uc.mem_write(G + 8, struct.pack('<I', 77))
    call(s2, 0x135EE)
    pct = i32(s2, G + 8)
    s2.poke(R + 0x11, 0xEE)
    s2.uc.reg_write(UC_ARM_REG_R0, pct & 0xFF)
    s2.call_isr(0x4A38)
    print('    percent word %d, [0xED] = 0x%02X, bucket [0xEC] = %d, VCELL %d, TEMP %d' % (
        pct, s2.u8(R + 0x11), s2.u8(R + 0x10), i32(s2, G + 4), i32(s2, G + 0xC)))


def sec_init(path):
    s = booted(path)
    prof = s.b(0x20000208, 80)
    print('# 4. gauge init 0x13500, profile copy in RAM 0x20000208 (80 bytes):')
    for k in range(0, 80, 16):
        print('    %02X: %s' % (0x10 + k, prof[k:k + 16].hex(' ')))
    src = open(path, 'rb').read().find(prof)
    print('    the same 80 bytes are in the image at 0x%X' % src if src >= 0 else '    not found verbatim in the image')
    for label, regs in (('blank gauge (all registers 0)', {}),
                        ('gauge already holding the profile, active, bit 7 of reg 0x0B set',
                         dict([(0x10 + i, prof[i]) for i in range(80)] + [(8, 0), (0xB, 0x80), (0, 0xA0), (4, 60)]))):
        s = booted(path)             # fresh session: one gauge hook pair only
        g = Gauge(s, regs)
        call(s, 0x13500)
        w = g.writes
        prof_w = [v for r, v in w if 0x10 <= r < 0x60]
        other = [(hex(r), hex(v)) for r, v in w if not 0x10 <= r < 0x60]
        print('  %s: %d writes; profile bytes written: %d (equal to the copy: %s); other writes: %s' % (
            label, len(w), len(prof_w), bytes(prof_w) == prof, other))
        print('    afterwards chip id word 0x%X, percent %d, writes in order: %s' % (
            i32(s, G), i32(s, G + 8), [(hex(r), hex(v)) for r, v in w if not 0x10 <= r < 0x60][:8]))


def sec_charger(path):
    print('# 5. charger pins: P1.17 -> bit 0, P1.16 -> bit 1 of the sampled value (0x2018)')
    s = Session(open(path, 'rb').read())
    s.gpio[E.P1] &= ~((1 << 16) | (1 << 17))
    s.boot()
    s.watch(0x20000055, 0x20000056)
    s.mark(0x2018)
    s.run_ms(3000)
    calls = s.pc_marks.get(0x2018, [])
    print('  0x2018 called %d times in the first 3 s (period about %.2f ms)' % (
        len(calls), (calls[-1] - calls[len(calls) // 2]) / max(1, len(calls) - 1 - len(calls) // 2)))
    for p17, p16, label in ((1, 0, 'P1.17 high'), (1, 1, 'P1.17 + P1.16 high'), (0, 1, 'P1.16 high only'),
                            (0, 0, 'both low')):
        s.watch_log = []
        t0 = s.t_ms
        s.gpio_set(E.P1, 17, p17)
        s.gpio_set(E.P1, 16, p16)
        s.run_ms(600)
        ch = [(round(t - t0, 1), '0x%X' % a, v) for t, pc, a, sz, v in s.watch_log]
        print('  %-20s -> writes %s ; now charging[0x55]=%d full[0x56]=%d' % (
            label, ch, s.u8(0x20000055), s.u8(0x20000056)))
    print('  glitch shorter than the debounce: P1.17 high for 100 ms')
    s.watch_log = []
    s.gpio_set(E.P1, 17, 1); s.run_ms(100); s.gpio_set(E.P1, 17, 0); s.run_ms(500)
    print('    writes %s' % [(round(t, 1), hex(a), v) for t, pc, a, sz, v in s.watch_log])


def sec_poll(path):
    print('# 6. gauge poll: 0x135EE calls and A7 frames in 2.4G, idle, link up')
    img = bytearray(open(path, 'rb').read())
    img[0x800A] = 2
    img[0x8001] = 19
    s = Session(bytes(img))
    s.auto_ack = True
    g = Gauge(s, {4: 60, 2: 0x31, 3: 0x00, 6: 130, 0: 0xA0})
    s.boot()
    s.run_ms(3000)
    s.inject(bytes((0x5B, 0x32, 0x8D)))
    s.mark(0x135EE)
    s.watch(0x2000010A, 0x2000010B)
    s.run_ms(2000)
    w = [(round(t), v) for t, pc, a, sz, v in s.watch_log if a == 0x2000010A]
    if len(w) > 2:
        print('  poll counter [0x10A] steps: %s ... (one step per %.0f ms)' % (w[:4], (w[-1][0] - w[0][0]) / (len(w) - 1)))
    # jump the counter near its limit instead of waiting 30 s
    s.uc.mem_write(0x2000010A, struct.pack('<H', 297))
    n0 = len(s.uart_tx)
    s.run_ms(1000)
    print('  0x135EE calls at %s ms; frames: %s' % (s.pc_marks.get(0x135EE), [(t, f.hex(' ')) for t, f in s.uart_tx[n0:] if f != b'\x61\x0d\x0a']))
    print('  [0xED]=%d [0xEC]=%d' % (s.u8(0x200000ED), s.u8(0x200000EC)))


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    path = sys.argv[1]
    what = sys.argv[2] if len(sys.argv) > 2 else 'all'
    for name, fn in (('scale', sec_scale), ('init', sec_init), ('charger', sec_charger), ('poll', sec_poll)):
        if what in (name, 'all'):
            fn(path)


if __name__ == '__main__':
    main()
