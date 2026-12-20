#!/usr/bin/env python3
"""Drive the ND75 V1.03 radio config path (0x4448 -> 0x4818 -> 0x5644) in Unicorn
with synthetic 34-byte module frames (0x81 ... sum) and read back the 0x91 reply.
usage: python3 -I radio_emu.py IMG [frames] [edge] [nobegin] [wrap] [full]
See docs/FIRMWARE_RADIO_IMAGE.md. 
Never touches hardware. Needs emu.py (tools/fw) next to this file."""
import os, sys, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from emu import Emu, MAGIC_RET
from unicorn.arm_const import *

R = 0x200000DC                  # radio state block
RXBUF, RXCNT, RXRDY = 0x200025EC, 0x2000025B, 0x2000025E
TXBUF, TXLEN = 0x2000260E, 0x2000025D
PAY, REPLY, RFLAG = 0x20001499, 0x20001479, 0x20000142
TOTAL, CUR, EXTA = 0x200000D4, 0x200000D0, 0x200000CC
UISTATE, CURSOR = 0x200001D9, 0x200001DB
PEND = [0x20000058, 0x2000005C, 0x2000005A, 0x2000005B, 0x200000AE, 0x20000059, 0x2000005D]


def host_frame(cmd, ln, chunk, data=b''):
    """The 32-byte frame the PC driver sends (without HID report id):
    cmd len chunk data[28] sum(0..30)."""
    data = bytes(data) + b'\0' * (28 - len(data))
    f = bytes((cmd, ln, chunk)) + data
    return f + bytes((sum(f) & 0xFF,))


def module_frame(f32):
    """What the MCU expects on UART RX: 0x81, the 32 bytes, sum of the 33."""
    b = b'\x81' + f32
    return b + bytes((sum(b) & 0xFF,))


def chunk_frame(idx, data28):
    return host_frame(0x80 | (idx >> 16), idx & 0xFF, (idx >> 8) & 0xFF, data28)


def begin_frame(total, b0=1):
    return host_frame(0x7F, 0x03, 0x00, bytes((b0, total & 0xFF, total >> 8 & 0xFF, total >> 16 & 0xFF)))


class Radio:
    def __init__(self, img, boot_slices=150):
        self.e = e = Emu(img)
        e.reset_boot(); e.uc.reg_write(UC_ARM_REG_PC, e.pc0 & ~1)
        e.run_slices(boot_slices)
        self.calls = []
        uc = e.uc
        e.regs[0x40054014] = 0x60     # UART LSR: THR empty, so the TX start (0x13BDE) does not spin
        # skip pure delay 0x7FD6 (busy-wait), log interesting calls
        uc.hook_add(4, self._skip, begin=0x7FD6, end=0x7FD6)    # 4 = UC_HOOK_CODE
        for a, n in ((0x5644, 'h81'), (0xDEEE, 'SaveState'), (0x10730, 'EnterUserPictures'),
                     (0x1368E, 'TimersOn'), (0x10148, 'DrawStatus'), (0x6DD2, 'erase'),
                     (0x60C0, 'MatrixOff'), (0x13764, 'PwmPinsGpio')):
            uc.hook_add(4, self._log, begin=a, end=a, user_data=n)
        self.skip_save = True
        uc.hook_add(4, self._save, begin=0xDEEE, end=0xDEEE)

    def _skip(self, uc, a, s, u):
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

    def _save(self, uc, a, s, u):
        if self.skip_save:            # internal-flash page write: not modelled, skip
            uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

    def _log(self, uc, a, s, n):
        if n == 'erase':
            self.calls.append(('erase', hex(uc.reg_read(UC_ARM_REG_R0))))
        else:
            self.calls.append(n)

    def w8(self, a, v): self.e.uc.mem_write(a, bytes((v,)))
    def r8(self, a): return self.e.uc.mem_read(a, 1)[0]
    def r32(self, a): return struct.unpack('<I', self.e.uc.mem_read(a, 4))[0]
    def rd(self, a, n): return bytes(self.e.uc.mem_read(a, n))

    def call(self, fn):
        e = self.e
        e.call_at(fn, MAGIC_RET & ~1, count=5_000_000,
                  regs={UC_ARM_REG_LR: MAGIC_RET | 1})

    def send(self, f32, raw=None, mode=2):
        """Deliver one UART frame and return (handled, reply34 or None)."""
        b = raw if raw is not None else module_frame(f32)
        self.w8(R + 2, mode)        # link mode 2 = 2.4G
        self.w8(R + 0, 0)           # no TX token: 0x4448 goes straight to the parser
        self.w8(R + 7, 0)
        self.e.uc.mem_write(RXBUF, b)
        self.w8(RXCNT, len(b) & 0xFF); self.w8(RXRDY, 1)
        self.w8(RFLAG, 0)
        n0 = self.calls.count('h81')
        self.call(0x4448)
        handled = self.calls.count('h81') > n0
        if not self.r8(RFLAG):
            return handled, None
        # second pass: TX token set, nothing else pending -> 0x47E0 builds the 0x91 reply
        for a in PEND: self.w8(a, 0)
        for o in (8, 9, 0xA, 0xB, 0xC, 0xD, 0xE): self.w8(R + o, 0)
        self.w8(R + 0, 1); self.w8(RXRDY, 0)
        self.e.uc.mem_write(TXBUF, b'\0' * 34)
        self.call(0x4448)
        return handled, (self.rd(TXBUF, self.r8(TXLEN)) if self.r8(TXLEN) else None)


def payload_one_frame(seed=1):
    hdr = bytearray(b'\xff' * 256); hdr[0] = 1; hdr[1] = 50
    px = bytes(((i * 7 + seed * 13) ^ (i >> 8)) & 0xFF for i in range(135 * 240 * 2))
    return bytes(hdr) + px


def spi_sniff(r):
    """Record raw SPI flash commands (cmd, 24-bit address as sent) before the model applies them."""
    xf = r.e.xf; raw = []; orig = xf.cs_high
    def cs_high():
        b = xf.buf
        if b and b[0] in (0x02, 0x20) and len(b) >= 4:
            raw.append((b[0], b[1] << 16 | b[2] << 8 | b[3]))
        orig()
    xf.cs_high = cs_high
    return raw


def upload(r, pl, order=None, total=None):
    n = (len(pl) + 27) // 28
    r.send(begin_frame(n if total is None else total))
    for i in (order if order is not None else range(n)):
        d = pl[i * 28:(i + 1) * 28]; d = d + b'\xff' * (28 - len(d))
        h, rep = r.send(chunk_frame(i, d))
        exp = bytes((0x80 | (i >> 16), i & 0xFF, (i >> 8) & 0xFF))
        assert rep and rep[0] == 0x91 and rep[1:4] == exp and rep[4:32] == b'\0' * 28, (i, rep)
        assert rep[32] == sum(exp) & 0xFF and rep[33] == (0x91 + 2 * sum(exp)) & 0xFF
    return n


def bad_ranges(r, pl):
    m = r.e.xf.mem[0x740000:0x740000 + len(pl)]
    bad = [i for i in range(len(pl)) if m[i] != pl[i]]
    out = []
    for i in bad:
        if out and out[-1][1] == i - 1: out[-1][1] = i
        else: out.append([i, i])
    return [(hex(0x740000 + a), b - a + 1) for a, b in out]


def state(r):
    return 'ui=%d cursor=%d total=%d cur=%d saves=%d timers_on=%d pictures=%d' % (
        r.r8(UISTATE), r.r8(CURSOR), r.r32(TOTAL), r.r32(CUR), r.calls.count('SaveState'),
        r.calls.count('TimersOn'), r.calls.count('EnterUserPictures'))


def main():
    img = open(sys.argv[1], 'rb').read()
    tests = sys.argv[2:] or ['frames', 'edge']
    small = bytes((i * 31 + 7) & 0xFF for i in range(300 * 28))     # 300 frames, 3 sectors
    if 'frames' in tests:
        r = Radio(img)
        f = begin_frame(2324)
        h, rep = r.send(f)
        print('7F host ', f.hex(' ')); print('7F uart ', module_frame(f).hex(' '))
        print('7F reply', rep.hex(' '), state(r), r.calls)
        for idx in (0, 1, 0x123, 0x10203):
            f = chunk_frame(idx, bytes(range(0x10, 0x10 + 28)))
            h, rep = r.send(f)
            a = 0x740000 + 28 * idx
            print('8x %#x reply %s ext %#x flash %s' % (idx, rep.hex(' '), r.r32(EXTA), r.e.xf.mem[a % len(r.e.xf.mem):][:28].hex()))
        f = chunk_frame(5, b'\xAA' * 28)
        bad = bytearray(module_frame(f)); bad[-1] ^= 1
        print('bad module sum  ->', r.send(f, raw=bytes(bad)))
        bad = bytearray(module_frame(f)); bad[0] = 0x80; bad[-1] = sum(bad[:-1]) & 0xFF
        print('header 0x80     ->', r.send(f, raw=bytes(bad)))
        print('33 bytes        ->', r.send(f, raw=module_frame(f)[:33]))
        print('link mode 1     ->', r.send(f, mode=1))
        hs = bytearray(f); hs[31] ^= 0x55
        h, rep = r.send(bytes(hs))
        print('bad host sum    ->', h, rep.hex(' ') if rep else None, 'flash', r.e.xf.mem[0x740000 + 140:0x740000 + 144].hex())
    if 'full' in tests:
        r = Radio(img); pl = payload_one_frame()
        n = upload(r, pl)
        print('full: %d frames, flash==payload %s, erases %d, %s' % (n, r.e.xf.mem[0x740000:0x740000+len(pl)] == pl,
              sum(1 for c in r.calls if isinstance(c, tuple)), state(r)))
        r.e.run_slices(200)
        print('  blits after 200 main-loop slices:', [b for b in r.e.hle_log if b[5] in ('0x740100',)][:2])
    if 'edge' in tests:
        for name, order, kw in (
                ('in order', list(range(300)), {}),
                ('swap 146/147 (147 first)', list(range(146)) + [147, 146] + list(range(148, 300)), {}),
                ('146 repeated after 150', list(range(151)) + [146] + list(range(151, 300)), {}),
                ('frame 100 dropped', [i for i in range(300) if i != 100], {}),
                ('last frame 299 dropped', list(range(299)), {}),
                ('reverse order', list(range(299, -1, -1)), {})):
            r = Radio(img)
            upload(r, small, order, **kw)
            print('%-26s bad=%s %s' % (name, bad_ranges(r, small)[:4], state(r)))
    if 'nobegin' in tests:
        r = Radio(img)
        print('before: ', state(r))
        for i in range(3):
            h, rep = r.send(chunk_frame(i, b'\x5a' * 28))
        print('8x without 7F: flash', r.e.xf.mem[0x740000:0x740008].hex(), state(r), rep.hex(' '))
    if 'wrap' in tests:
        r = Radio(img); raw = spi_sniff(r)
        r.send(begin_frame(1))
        for idx in (327679, 327680, 327826):
            r.send(chunk_frame(idx, b'\x00' * 28))
            print('idx %d -> addr %#x, SPI cmds %s' % (idx, 0x740000 + 28 * idx, [(hex(c), hex(a)) for c, a in raw]))
            raw.clear()


if __name__ == '__main__':
    main()
