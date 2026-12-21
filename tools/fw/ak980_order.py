#!/usr/bin/env python3
"""What the ND75 V1.03 firmware does with radio image chunks in the byte order
a third-party AK980 PRO document gives (`i & FF`, `0x80 | i >> 16`, `i >> 8`)
instead of the order the ND75 driver uses (`0x80 | i >> 16`, `i & FF`, `i >> 8`).

Emulation only (Unicorn, tools/fw/emu.py + radio_emu.py). Nothing is sent to
any device. Internal-flash erase/program (0x137E0 / 0x13814) are logged and
skipped, so the emulated keyboard keeps running; ZeroKeymaps (0x1EF4),
FactoryReset (0x1DC0), SaveState (0xDEEE) and external-flash erase/program
are logged too.

usage: python3 -I ak980_order.py IMG [N [SLICES]]   or   IMG unknown
  N chunks (default 48); SLICES > 0 also runs chunk 15 (= command 0x0F)
  alone and then that many main-loop slices, to see the reset follow
See docs/CROSSCHECK_AK980.md section 4.
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from radio_emu import Radio, host_frame, begin_frame, payload_one_frame, spi_sniff  # noqa: E402
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1  # noqa: E402


def nd75_chunk(i, d):
    return host_frame(0x80 | (i >> 16), i & 0xFF, (i >> 8) & 0xFF, d)


def ak980_chunk(i, d):
    return host_frame(i & 0xFF, 0x80 | (i >> 16), (i >> 8) & 0xFF, d)


class Logged(Radio):
    def __init__(self, img):
        super().__init__(img)
        self.ev = []
        uc = self.e.uc
        uc.hook_add(4, self._erase, begin=0x137E0, end=0x137E0)
        uc.hook_add(4, self._prog, begin=0x13814, end=0x13814)
        for a, n in ((0x1EF4, 'ZeroKeymaps'), (0x1DC0, 'FactoryReset'), (0xDEEE, 'SaveState')):
            uc.hook_add(4, self._mark, begin=a, end=a, user_data=n)

    def _ret(self, uc, r0=0):
        uc.reg_write(UC_ARM_REG_R0, r0)
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

    def _erase(self, uc, a, s, u):
        self.ev.append(('iflash-erase', hex(uc.reg_read(UC_ARM_REG_R0))))
        self._ret(uc)

    def _prog(self, uc, a, s, u):
        self.ev.append(('iflash-program', hex(uc.reg_read(UC_ARM_REG_R0)), uc.reg_read(UC_ARM_REG_R1)))
        self._ret(uc, 0)

    def _mark(self, uc, a, s, n):
        self.ev.append((n,))


def run(img, n, build, label):
    r = Logged(img)
    raw = spi_sniff(r)
    pl = payload_one_frame()
    total = (len(pl) + 27) // 28
    r.send(begin_frame(total))
    print(f'--- {label}: begin 7F (total {total}), then chunks 0..{n - 1}')
    for i in range(n):
        d = pl[i * 28:(i + 1) * 28]
        f = build(i, d)
        r.ev.clear()
        k = len(raw)
        handled, rep = r.send(f)
        ext = [(hex(c), hex(a)) for c, a in raw[k:]]
        ev = r.ev + ([('ext', ext[:2] + (['...'] if len(ext) > 2 else []))] if ext else [])
        tag = 'img' if f[0] & 0xF0 == 0x80 else 'CMD %02x' % f[0]
        print(f'#{i:3d} wire {f[0]:02x} {f[1]:02x} {f[2]:02x}  {tag:7s} reply={rep[1:4].hex() if rep else None} {ev}')
    print('ui state', r.r8(0x200001D9), 'ext flash 0x740000..+16:', bytes(r.e.xf.mem[0x740000:0x740010]).hex())


def reset_follow(img, with_begin, slices):
    """Chunk 15 in the AK980 order is radio command 0x0F (reset blink). Run the
    main loop afterwards and see whether the factory reset 0x1DC0 follows."""
    r = Logged(img)
    pl = payload_one_frame()
    if with_begin:
        r.send(begin_frame((len(pl) + 27) // 28))
    r.ev.clear()
    r.send(ak980_chunk(15, pl[15 * 28:16 * 28]))
    s1 = r.r8(0x20000145)
    r.e.run_slices(slices)
    print(f'--- chunk 15 alone, 7F first={with_begin}: S[1] after frame = {s1:#x}, '
          f'after {slices} slices: {[e for e in r.ev if e[0] != "iflash-program"]}')


def unknown_probe(img, cmds=(0x01, 0x7E, 0x90, 0x9F, 0xF5, 0xFF), slices=400):
    """Command bytes the firmware does not handle: reply only, no side effect?
    (Basis for the pass-through idea in docs/CROSSCHECK_AK980.md section 6.)"""
    r = Logged(img)
    raw = spi_sniff(r)
    for c in cmds:
        ui0, s0 = r.r8(0x200001D9), r.r8(0x20000145)
        r.ev.clear()
        k = len(raw)
        _, rep = r.send(host_frame(c, 0, 0))
        r.e.run_slices(slices)
        print(f'--- unknown cmd {c:02x}: reply={rep.hex() if rep else None} events={r.ev} ext={raw[k:]} '
              f'ui {ui0}->{r.r8(0x200001D9)} S[1] {s0:#x}->{r.r8(0x20000145):#x}')


def ff_chunk_probe(img, idx=2, slices=400):
    """One 8x frame with 28 bytes of FF at an index whose 28 bytes do not touch
    a 4 KB sector start, sent after boot with no 7F. On NOR flash a program of
    FF changes no bit, so the external flash should stay as it was (the model
    has AND semantics). Preloads a pattern to stand for an existing picture."""
    r = Logged(img)
    raw = spi_sniff(r)
    pat = bytes((i * 37 + 11) & 0xFF for i in range(0x2000))
    r.e.xf.mem[0x740000:0x742000] = pat
    before = bytes(r.e.xf.mem)
    ui0 = r.r8(0x200001D9)
    _, rep = r.send(chunk := host_frame(0x80 | (idx >> 16), idx & 0xFF, (idx >> 8) & 0xFF, b'\xff' * 28))
    r.e.run_slices(slices)
    after = bytes(r.e.xf.mem)
    diff = [hex(i) for i in range(len(before)) if before[i] != after[i]][:8]
    ops = sorted({(hex(c), hex(a)) for c, a in raw})
    print(f'--- 8x idx {idx}: frame {chunk[:3].hex()} reply={rep[:4].hex() if rep else None} '
          f'SPI ops {ops[:3]}{"..." if len(ops) > 3 else ""} ({len(raw)}) changed bytes {diff} '
          f'ui {ui0}->{r.r8(0x200001D9)} total={r.r32(0x200000D4)} events={r.ev}')


def main():
    img = open(sys.argv[1], 'rb').read()
    assert len(img) == 262144 and sum(struct.unpack('<131072H', img)) & 0xFFFF == 0x25FD, 'not V1.03'
    if len(sys.argv) > 2 and sys.argv[2] == 'unknown':
        unknown_probe(img)
        ff_chunk_probe(img, 2)
        ff_chunk_probe(img, 146)   # 0x741000 boundary word: erases a sector (shows the trap)
        return
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 48
    run(img, 4, nd75_chunk, 'ND75 driver order')
    run(img, n, ak980_chunk, 'AK980 document order')
    slices = int(sys.argv[3]) if len(sys.argv) > 3 else 0
    if slices:
        reset_follow(img, False, slices)
        reset_follow(img, True, slices)


if __name__ == '__main__':
    main()
