#!/usr/bin/env python3
"""Macro playback (key kind 6) in the emulated V1.03 firmware (offline, Unicorn).

  python3 -I macro_emu.py FW.bin [usb|modes|edge|cross|radio|all]

Builds macro data the way desktop/nd75-protocol/src/macros.rs encodes it
(offset table, 8-byte header with events*2, 8-byte events
[0, 0, value, type, delay lo, delay hi, 0, 0x50]), puts it at 0xA000 of a copy
of the image, binds matrix key "a" (col 1, row 3) to [6, idx, mode, count] in
the base keymap page 0x9400 and presses / releases the key in session.py.

USB mode: every write the firmware makes to the boot report (0x20000099..A0)
and to the mouse report (0x2000008C..90) is printed with its virtual time.
Radio (2.4G) mode: every UART frame to the module is printed with its time.
The radio TX model holds the TX-ready byte at 0 for the frame's wire time
(10 bits per byte at 115385 baud) plus 1 ms, as FIRMWARE_UI_WIRELESS 2.1 says;
the module ACK (61 0D 0A) comes back 300 us after the frame is complete.
Times are virtual (session.py: 150 us per slice; the macro tick itself comes
from the 0.5 ms SysTick) and so are M. Nothing is sent anywhere. See
docs/FIRMWARE_DECODE_5.md section 3.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from session import Session  # noqa: E402

KEY_A_COLROW = (1, 3)
BOOT, MOUSE, CONS = 0x20000099, 0x2000008C, 0x20000074
ACK = b'\x61\x0d\x0a'


# ---------------------------------------------------------------- encoder
def ev(value, typ, delay):
    return bytes((0, 0, value, typ, delay & 0xFF, (delay >> 8) & 0xFF, (delay >> 16) & 0xFF,
                  0x50 | ((delay >> 24) & 0x0F)))


def key(u, down, d):
    return ev(u, 0xB0 if down else 0x30, d)


def encode(macros):
    """Same byte layout as macros.rs encode_macros (no terminator packet)."""
    data = bytearray(400)
    for i, m in enumerate(macros):
        off = len(data)
        data[i * 4:i * 4 + 2] = off.to_bytes(2, 'little')
        data += (len(m) * 2).to_bytes(2, 'little') + bytes(6)
        for e in m:
            data += e
    return bytes(data)


# ---------------------------------------------------------------- session
class MacroSession(Session):
    def __init__(self, img, radio_model=False, **kw):
        super().__init__(img, **kw)
        self.radio_model = radio_model
        self.tx_busy_until = 0.0
        self.ack_at = []

    def _tx_hook(self, uc, a, s, u):
        n = uc.mem_read(0x2000025D, 1)[0]
        f = bytes(uc.mem_read(0x2000260E, n))
        self.uart_tx.append((round(self.t_ms, 2), f))
        if self.radio_model:
            wire = len(f) * 10 / 115385.0 * 1000.0
            self.tx_busy_until = self.t_ms + wire + 1.0
            if self.auto_ack and f != ACK:
                self.ack_at.append(self.t_ms + wire + 0.3)
        elif self.auto_ack and f != ACK:
            self.rxq.append(ACK)

    def slice(self):
        super().slice()
        if self.radio_model:
            while self.ack_at and self.ack_at[0] <= self.t_ms:
                self.ack_at.pop(0)
                self.rxq.append(ACK)
            if self.t_ms < self.tx_busy_until:
                # the frame is still on the wire: keep TX-ready R[0] at 0
                self.uc.mem_write(0x200000DC, b'\x00')


def build(path, macros, ent, link=0):
    img = bytearray(open(path, 'rb').read())
    img[0x8001] = 19                       # an effect id != 0 so the matrix is scanned
    img[0x800A] = link
    img[0x963C:0x9640] = bytes((0, 0, 0xAA, 0x55))
    data = encode(macros)
    img[0xA000:0xA000 + len(data)] = data
    slot = img[0x1462C + KEY_A_COLROW[0] * 8 + KEY_A_COLROW[1]] * 4
    img[0x9400 + slot:0x9404 + slot] = bytes(ent)
    s = MacroSession(bytes(img), radio_model=bool(link))
    s.auto_ack = True
    s.boot()
    s.run_ms(3500)
    if link:
        s.inject(bytes((0x5B, 0x32, 0x8D)))
        s.run_ms(400)
    return s


def run_usb(path, macros, ent, script, label, show=40):
    s = build(path, macros, ent)
    s.watch(BOOT, BOOT + 7)
    s.watch(MOUSE, MOUSE + 4)
    s.watch(CONS, CONS + 2)
    s.mark(0x22F6)
    t0 = s.t_ms
    s.watch_log = []
    for action, ms in script:
        if action == 'press':
            s.press(KEY_A_COLROW)
        elif action == 'release':
            s.release(KEY_A_COLROW)
        s.run_ms(ms)
    prev, lines = None, []
    # replay the write log into a state model so each line is one visible state
    st = {a: 0 for a in range(BOOT, BOOT + 8)}
    st.update({a: 0 for a in range(MOUSE, MOUSE + 5)})
    st.update({a: 0 for a in range(CONS, CONS + 3)})
    for t, pc, a, size, v in s.watch_log:
        for k in range(size):
            if a + k in st:
                st[a + k] = (v >> (8 * k)) & 0xFF
        b = bytes(st[x] for x in range(BOOT, BOOT + 8))
        m = bytes(st[x] for x in range(MOUSE + 1, MOUSE + 5))
        c = bytes(st[x] for x in range(CONS + 1, CONS + 3))
        if (b, m, c) != prev:
            lines.append('  %8.1f ms  boot=%s mouse(btn,x,y,wheel)=%s cons=%s  pc=%05X' % (
                t - t0, b.hex(' '), m.hex(' '), c.hex(' '), pc))
            prev = (b, m, c)
    print('## %s  key entry %s' % (label, bytes(ent).hex(' ')))
    for ln in lines[:show]:
        print(ln)
    if len(lines) > show:
        print('  ... %d more state changes' % (len(lines) - show))
    ticks = [x for x in s.pc_marks.get(0x22F6, []) if x >= t0]
    if len(ticks) > 1:
        print('  MacroTick calls: %d over %.0f ms' % (len(ticks), ticks[-1] - ticks[0]))
    return s, lines


def run_radio(path, macros, ent, script, label, show=40):
    s = build(path, macros, ent, link=2)
    n0 = len(s.uart_tx)
    t0 = s.t_ms
    for action, ms in script:
        if action == 'press':
            s.press(KEY_A_COLROW)
        elif action == 'release':
            s.release(KEY_A_COLROW)
        s.run_ms(ms)
    fr = [(t - t0, f) for t, f in s.uart_tx[n0:] if f != ACK]
    print('## %s (2.4G)  key entry %s' % (label, bytes(ent).hex(' ')))
    for t, f in fr[:show]:
        print('  %8.2f ms  %s' % (t, f.hex(' ')))
    if len(fr) > show:
        print('  ... %d more frames' % (len(fr) - show))
    return fr


A = 0x04
TAP_A = [key(A, True, 50), key(A, False, 50)]


def sec_usb(path):
    print('# 1. USB: timing of one macro, delays 50/50 and 7/300 ms units')
    run_usb(path, [TAP_A], [6, 0, 0, 1], [('press', 60), ('release', 400)], 'A down 50, A up 50, mode 0')
    m = [key(0xE1, True, 7), key(A, True, 7), key(A, False, 300), key(0xE1, False, 20), key(0x05, True, 20),
         key(0x05, False, 20)]
    run_usb(path, [m], [6, 0, 0, 1], [('press', 60), ('release', 600)], 'Shift+A, 300 wait, B, mode 0')
    print('# 1b. app wheel step: wheel 0xFF then empty 0x90 press, then left click')
    m = [ev(0xFF, 0x20, 1), ev(0, 0x90, 20), ev(1, 0x90, 20), ev(1, 0x10, 20)]
    run_usb(path, [m], [6, 0, 0, 1], [('press', 60), ('release', 200)], 'wheel up + left click')
    print('# 1c. values 0xB0..0xCF / 0xA8..0xAA in a key event go through 0x2176 like keymap codes')
    m = [key(0xB5, True, 20), key(0xB5, False, 20), key(0x80, True, 20), key(0x80, False, 20)]
    run_usb(path, [m], [6, 0, 0, 1], [('press', 60), ('release', 200)], 'value 0xB5 then 0x80 in key events')


def sec_modes(path):
    print('# 2. run modes, macro = A down 30, A up 30')
    m = [key(A, True, 30), key(A, False, 30)]
    for ent, script, label in [
        ([6, 0, 0, 0], [('press', 1000), ('release', 300)], 'mode 0, held 1 s'),
        ([6, 0, 1, 3], [('press', 60), ('release', 500)], 'mode 1 count 3'),
        ([6, 0, 1, 0], [('press', 60), ('release', 300)], 'mode 1 count 0'),
        ([6, 0, 2, 0], [('press', 60), ('release', 300), ('press', 60), ('release', 200)],
         'mode 2, second press at +360 ms'),
        ([6, 0, 3, 0], [('press', 330), ('release', 300)], 'mode 3 count 0, held 330 ms'),
        ([6, 0, 3, 4], [('press', 60), ('release', 500)], 'mode 3 count 4, held 60 ms'),
        ([6, 0, 4, 0], [('press', 60), ('release', 60), ('press', 60), ('release', 60), ('press', 60),
                        ('release', 60)], 'mode 4, three clicks'),
        ([6, 0, 0, 0], [('press', 60), ('release', 20), ('press', 60), ('release', 300)],
         'mode 0, pressed again at +80 ms'),
    ]:
        run_usb(path, [m], ent, script, label, show=24)


def sec_edge(path):
    print('# 3. edge cases')
    m = [key(A, True, 30), key(0x05, True, 30)]
    run_usb(path, [m], [6, 0, 0, 0], [('press', 60), ('release', 300)], 'macro ends with keys still down')
    m = [key(A, True, 1), key(A, False, 1), key(0x05, True, 1), key(0x05, False, 1)]
    run_usb(path, [m], [6, 0, 0, 0], [('press', 60), ('release', 100)], '1 ms delays')
    m = [key(A, True, 0), key(A, False, 0)]
    run_usb(path, [m], [6, 0, 0, 0], [('press', 60), ('release', 100)], 'delay 0 (app never writes 0)')
    m1 = [key(0x05, True, 400), key(0x05, False, 10)]
    s = build(path, [TAP_A, m1], [6, 1, 0, 0])
    s.watch(BOOT, BOOT + 7)
    print('## physical Shift held while macro 1 (B down 400, B up) ends; macro idx 1')
    t0 = s.t_ms
    s.press('lshift'); s.run_ms(100)
    s.press(KEY_A_COLROW); s.run_ms(60); s.release(KEY_A_COLROW); s.run_ms(600)
    print('  boot report with Shift still physically held: %s (byte 0 = modifiers)' % s.b(BOOT, 8).hex(' '))
    s.release(); s.run_ms(100)


def build2(path, macros, ent_a, ent_b):
    """Two macro keys: "a" (col 1, row 3) and "b" (col 6, row 4)."""
    img = bytearray(open(path, 'rb').read())
    img[0x8001] = 19
    img[0x963C:0x9640] = bytes((0, 0, 0xAA, 0x55))
    data = encode(macros)
    img[0xA000:0xA000 + len(data)] = data
    for (c, r), ent in (((1, 3), ent_a), ((6, 4), ent_b)):
        slot = img[0x1462C + c * 8 + r] * 4
        img[0x9400 + slot:0x9404 + slot] = bytes(ent)
    s = MacroSession(bytes(img))
    s.auto_ack = True
    s.boot()
    s.run_ms(3500)
    return s


def sec_cross(path):
    print('# 5. two macro keys: "a" -> macro 0 (A taps), "b" -> macro 1 (B taps)')
    m0 = [key(A, True, 30), key(A, False, 30)]
    m1 = [key(0x05, True, 30), key(0x05, False, 30)]
    for ea, eb, label in (([6, 0, 2, 0], [6, 1, 0, 0], 'macro 0 mode 2 running, tap "b" (macro 1, mode 0) at +200 ms'),
                          ([6, 0, 1, 20], [6, 1, 0, 0], 'macro 0 mode 1 x20 running, tap "b" at +200 ms'),
                          ([6, 0, 4, 0], [6, 1, 0, 0], 'macro 0 mode 4: press "a", then tap "b" (mode 0)'),
                          ([6, 0, 0, 0], [6, 1, 0, 0], 'mode 0: "a" pressed again at +45 ms, mid-macro')):
        s = build2(path, [m0, m1], ea, eb)
        s.watch(BOOT, BOOT + 7)
        t0 = s.t_ms
        if 'again' in label:
            s.press((1, 3)); s.run_ms(20); s.release((1, 3)); s.run_ms(25)
            s.press((1, 3)); s.run_ms(20); s.release((1, 3)); s.run_ms(300)
        else:
            s.press((1, 3)); s.run_ms(60); s.release((1, 3)); s.run_ms(140)
            s.press((6, 4)); s.run_ms(60); s.release((6, 4)); s.run_ms(400)
        st, prev, out = {a: 0 for a in range(BOOT, BOOT + 8)}, None, []
        for t, pc, a, size, v in s.watch_log:
            for k in range(size):
                if a + k in st:
                    st[a + k] = (v >> (8 * k)) & 0xFF
            b = bytes(st[x] for x in range(BOOT, BOOT + 8))
            if b != prev:
                out.append('%.0f:%s' % (t - t0, b[2:4].hex()))
                prev = b
        print('## ' + label)
        print('  boot slots 1-2 over time: ' + ' '.join(out[:40]))
        print('  running flag [0x67]=%d, current macro [0x63]=%d, mode [0x64]=%d' % (
            s.u8(0x20000067), s.u8(0x20000063), s.u8(0x20000064)))


def sec_radio(path):
    print('# 4. 2.4G: the same macros as UART frames')
    run_radio(path, [TAP_A], [6, 0, 0, 0], [('press', 60), ('release', 300)], 'A down 50, A up 50')
    for d in (1, 2, 3, 5):
        m = [key(A, True, d), key(A, False, d), key(0x05, True, d), key(0x05, False, d)]
        run_radio(path, [m], [6, 0, 0, 0], [('press', 60), ('release', 100)], 'tap A, tap B, %d ms delays' % d)
    m = [ev(0xFF, 0x20, 1), ev(0, 0x90, 20), ev(1, 0x90, 20), ev(1, 0x10, 20)]
    run_radio(path, [m], [6, 0, 0, 0], [('press', 60), ('release', 200)], 'wheel up + left click')


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    path = sys.argv[1]
    what = sys.argv[2] if len(sys.argv) > 2 else 'all'
    for name, fn in (('usb', sec_usb), ('modes', sec_modes), ('edge', sec_edge), ('cross', sec_cross),
                     ('radio', sec_radio)):
        if what in (name, 'all'):
            fn(path)


if __name__ == '__main__':
    main()
