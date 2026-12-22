#!/usr/bin/env python3
"""Key handling questions put to the real V1.03 code (offline, Unicorn).

A booted session (session.py), then single key events through the real key path
0x318E, or whole key presses through the matrix, with the USB send routine
0xA90 replaced by a recorder. Nothing is sent anywhere.

  codes   which codes a stock keymap can put into a boot-report slot, per layout, with and without Fn
  fnkey   a kind-2 entry with usage 0xAF acts as a second Fn key
  high    usages 0x78 and above from the key map: what the host gets
  mods    a kind-2 entry with modifiers only
  cross   releasing another macro key while a mode 3 or 4 macro runs
  retry   which radio frames are repeated when the module does not answer
  all

usage: python3 -I keys_emu.py IMG [codes|fnkey|high|mods|cross|retry|all]
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import session as S  # noqa: E402
from unicorn import UC_HOOK_CODE  # noqa: E402
from unicorn.arm_const import UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2  # noqa: E402

RAM = 0x20000000
DEF, POS = 0x146D4, 0x1462C
MAGIC = 0x55AA0000


class Keys(S.Session):
    def __init__(self, img):
        super().__init__(img)
        self.usb = []
        self.uc.hook_add(UC_HOOK_CODE, self._send, begin=0xA90, end=0xA90)

    def _send(self, uc, a, s, u):
        ep, p, n = (uc.reg_read(r) for r in (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2))
        self.usb.append((round(self.t_ms, 1), ep, bytes(uc.mem_read(p, n))))
        uc.reg_write(UC_ARM_REG_R0, 0)
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR))

    def event(self, pos, down, code=None):
        """one accepted key change, as 0x36B2 hands it on"""
        self.poke(RAM + 0x45, pos, self.u8(DEF + pos) if code is None else code)
        self.poke(RAM + 0x49, down)
        self.call_at(0x318E, S.E.MAGIC_RET & ~1, regs={UC_ARM_REG_LR: S.E.MAGIC_RET | 1})

    def bind(self, name, entry, page=0x9400):
        c, r = S.KEY[name]
        self.poke(page + 4 * self.u8(POS + 8 * c + r), *entry)
        self.uc.mem_write(page + 0x23C, struct.pack('<I', MAGIC))

    def reports(self):
        r, self.usb = self.usb, []
        return r


def booted(img):
    k = Keys(img)
    k.boot()
    k.run_ms(3500)
    k.poke(RAM + 0xDE, 0)                           # cable mode
    for p in (0x9400, 0xAC00):
        k.uc.mem_write(p, bytes(0x400))
    k.usb = []
    return k


def show(title, reps):
    print(f'  {title}')
    for t, ep, d in reps:
        print(f'    {t:8.1f} ms  ep{ep}  {d.hex(" ")}')


def codes(k):
    print('codes from 0x78 up in the six report slots, stock key map:')
    st = k.snapshot()
    for osid in range(4):
        for fn in (0, 1):
            out = {}
            for pos in range(120):
                k.restore(st)
                k.poke(RAM + 0x4C, osid), k.poke(RAM + 0x48, fn), k.poke(RAM + 0x145, 5)
                if k.u8(DEF + pos) == 0:
                    continue
                k.event(pos, 1)
                for v in k.b(RAM + 0x9B, 6):
                    if v >= 0x78:
                        out.setdefault(v, []).append(pos)
            print(f'  layout {osid} {"with Fn" if fn else "plain  "}:', ', '.join(f'{c:#x} from position {p}' for c, p in sorted(out.items())) or 'none')
    k.restore(st)


def fnkey(k):
    print('Caps Lock bound to 02 00 AF 00:')
    k.bind('caps', (2, 0, 0xAF, 0))
    k.press('caps')
    k.run_ms(60)
    print('  [0x48] while held:', k.u8(RAM + 0x48))
    k.press('f1')
    k.run_ms(60)
    k.release('f1')
    k.run_ms(60)
    k.release('caps')
    k.run_ms(60)
    show('Caps + F1:', k.reports())
    print('  [0x48] after release:', k.u8(RAM + 0x48))
    k.press('f1')
    k.run_ms(60)
    k.release('f1')
    k.run_ms(60)
    show('F1 alone:', k.reports())


def high(k):
    print('Caps Lock bound to usage 0x80, then with A held:')
    k.bind('caps', (2, 0, 0x80, 0))
    k.press('caps')
    k.run_ms(60)
    k.press('a')
    k.run_ms(60)
    k.release('caps')
    k.run_ms(60)
    k.release('a')
    k.run_ms(60)
    show('reports:', k.reports())


def mods(k):
    print('Caps Lock bound to 02 01 00 00 (left Ctrl):')
    k.bind('caps', (2, 1, 0, 0))
    k.tap('caps')
    show('reports:', k.reports())
    print('  consumer bytes left behind:', k.b(RAM + 0x75, 2).hex(' '))


def cross(k):
    st = k.snapshot()
    ev = b''.join(bytes((0, 0, v, 0xB0 if d else 0x30)) + struct.pack('<I', 40) for v, d in ((4, 1), (4, 0), (5, 1), (5, 0)))
    for mode in (3, 4, 2):
        k.restore(st)
        # two macros at offsets 0x40 and 0x80, both 4 events (count in halfwords x2)
        k.uc.mem_write(0xA000, struct.pack('<II', 0x40, 0x80))
        for o in (0x40, 0x80):
            k.uc.mem_write(0xA000 + o, struct.pack('<HHI', 8, 0, 0) + ev)
        k.bind('q', (6, 0, mode, 1))
        k.bind('caps', (6, 1, 0, 1))
        k.bind('tab', (6, 1, mode, 1))
        k.press('tab')                              # goes down first, so only its release comes later
        k.run_ms(30)
        k.press('q')
        k.run_ms(400)
        k.reports()
        t0 = k.t_ms
        k.release('tab')
        k.run_ms(700)
        r = [(round(t - t0, 1), e, d) for t, e, d in k.reports()]
        print(f'mode {mode}: Tab (another macro) comes up at 0 ms while Q is still held; running flag [0x67] = {k.u8(RAM + 0x67)}, last report at {r[-1][0] if r else "-"} ms, {len(r)} reports in 700 ms')
    k.restore(st)


def retry(k):
    k.poke(RAM + 0xDE, 2)
    k.poke(RAM + 0xEB, 1)
    k.poke(RAM + 0xE4, 0)
    k.run_ms(200)
    k.uart_tx = []
    print('2.4G, module silent:')
    k.press('a')
    k.run_ms(100)
    print('  key A down:', [(t, f.hex(' ')) for t, f in k.uart_tx])
    k.release('a')
    k.run_ms(100)
    k.uart_tx = []
    q = bytes([0x81, 0x20] + [0] * 31)
    k.inject(q + bytes([sum(q) & 255]))
    k.run_ms(100)
    print('  question 20:', [(t, f[:6].hex(' ') + ' ..') for t, f in k.uart_tx])


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    img = open(sys.argv[1], 'rb').read()
    what = sys.argv[2] if len(sys.argv) > 2 else 'all'
    k = booted(img)
    st = k.snapshot()
    for f in (codes, fnkey, high, mods, cross, retry):
        if what in ('all', f.__name__):
            k.restore(st)
            k.usb = []
            f(k)


if __name__ == '__main__':
    main()
