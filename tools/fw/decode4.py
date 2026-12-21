#!/usr/bin/env python3
"""Emulated experiments behind docs/FIRMWARE_DECODE_4.md (offline, Unicorn).

  python3 -I decode4.py FW.bin [reset|locks|keys|radio|stuck|leds|volume|watch|all]

Each section boots the real V1.03 image in session.py (same directory) with
modified flash pages where needed, plays a user story and prints what the
firmware did: flash pages erased/changed, RAM state, UART frames to the radio
module, LED PWM values. Nothing is sent anywhere; the image is only read.
Times are virtual (150 us per scan slice, see session.py) and so are M.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from session import Session, summary, R, KEY  # noqa: E402,F401

ACK = b'\x61\x0d\x0a'


def ev(t, c):
    return bytes((t, c, (t + c) & 0xFF))


def frame(cmd, ln, chunk, data=b'', bad=False):
    """34-byte module->MCU config frame: 81, cmd len chunk data[28] sum, outer sum."""
    f = bytes((cmd, ln, chunk)) + bytes(data) + bytes(28 - len(data))
    f += bytes((sum(f) & 0xFF,))
    m = b'\x81' + f
    return m + bytes(((sum(m) + bad) & 0xFF,))


def tx(s, since=0):
    return [(t, f.hex(' ')) for t, f in s.uart_tx[since:] if f != ACK]


def image(path, **pages):
    img = bytearray(open(path, 'rb').read())
    for a, v in pages.items():
        a = int(a[1:], 16)
        img[a:a + len(v)] = bytes(v)
    return bytes(img)


def fresh(img, link=None, up=True, ms=3500):
    s = Session(img)
    s.auto_ack = True
    s.boot()
    s.run_ms(ms)
    if link and up:
        s.inject(ev(0x5B, 0x32))
        s.run_ms(400)
    return s


def page_diff(before, after, lo=0x7000, hi=0xB400):
    out = []
    for pg in range(lo, hi, 0x400):
        a, b = before[pg:pg + 0x400], after[pg:pg + 0x400]
        if a != b:
            d = [i for i in range(0x400) if a[i] != b[i]]
            out.append('%05X: %d bytes changed (0x%X..0x%X)%s' % (
                pg, len(d), d[0], d[-1], ', now all zero' if b == bytes(0x400) else ''))
    return out


# ------------------------------------------------------------------ sections
def sec_reset(path):
    print('# Factory reset (Fn+Esc held), from a non-default state')
    p8 = bytearray(open(path, 'rb').read()[0x8000:0x8014])
    p8[1], p8[2], p8[4], p8[5], p8[0xA], p8[0xB], p8[0xD], p8[0xE], p8[0xF] = 3, 5, 2, 4, 2, 2, 9, 1, 0
    img = image(path, x8000=p8, x8400=[0x11] * 16, x9000=[1, 1, 1, 1, 1, 1, 3, 0, 4],
                x9400=range(1, 65), xAC00=range(1, 65), x9800=[0x5A] * 64, x9C00=[0x33] * 64,
                xA000=[0x44] * 16)
    for rel in (2500, 3200, 6400):
        s = fresh(img)
        s.mark(0xDE12, 0xB6FC, 0x1DC0)
        t0 = s.t_ms
        s.press('fn'); s.run_ms(50); s.press('esc'); s.run_ms(rel); s.release(); s.run_ms(4000)
        m = s.pc_marks
        print('hold %d ms: blink 0xDE12 at +%s ms, 0x1DC0 at +%s ms, 0xB6FC calls %d' % (
            rel, [round(x - t0 - 50) for x in m.get(0xDE12, [])], [round(x - t0 - 50) for x in m.get(0x1DC0, [])],
            len(m.get(0xB6FC, []))))
    s = fresh(img)
    s.watch(0x20000009); s.watch(0x2000010E)
    s.poke(0x200000B1, 0xE0)        # Alt+Tab / Alt+F4 / Win-lock-bit locks set in RAM
    print('before:', summary(s))
    before = s.flash(0, 0x40000)
    s.press('fn'); s.run_ms(50); s.press('esc'); s.run_ms(3500); s.release(); s.run_ms(10000)
    print('after: ', summary(s))
    for line in page_diff(before, s.flash(0, 0x40000)):
        print('   ', line)
    print('   page 0x8000 now', s.flash(0x8000, 0x14).hex(), '(ROM 0x7000 %s)' % before[0x7000:0x7014].hex())
    print('   page 0x9000 now', s.flash(0x9000, 0x10).hex(), 'bytes 3E/3F', s.flash(0x903E, 2).hex())
    print('   writes to [0x09]/[0x10E]:', [(t, hex(pc), hex(a), v) for t, pc, a, _, v in s.watch_log])
    p = s.power_cycle(); p.run_ms(3500)
    print('power cycle:', summary(p))


def sec_locks(path):
    print('# Win lock / Alt locks across a power cycle')
    s = fresh(image(path))
    s.watch(0x2000004F); s.mark(0xDEEE)
    s.press('fn'); s.run_ms(40); s.tap('lgui'); s.release(); s.run_ms(400)
    print('Fn+LGui:', summary(s), '| writer pc', [hex(pc) for _, pc, *_ in s.watch_log], 'saves', len(s.pc_marks.get(0xDEEE, [])),
          'flash 0x800E =', s.flash(0x800E, 1).hex())
    s.press('lgui'); s.run_ms(80); print('  LGui alone, boot report', s.b(0x20000099, 8).hex()); s.release(); s.run_ms(200)
    p = s.power_cycle(); p.run_ms(3500)
    print('power cycle:', summary(p))
    s = fresh(image(path, x800A=[2]), link=2)
    s.inject(frame(0x07, 0x1C, 0, bytes([0, 0, 1, 1, 1, 1, 3, 0, 4]))); s.run_ms(400)
    print('radio 07 settings [2..5]=1, [6]=3, [8]=4:', summary(s), 'flash 0x800E =', s.flash(0x800E, 1).hex())
    st = s.snapshot()
    p = s.power_cycle(); p.run_ms(3500)
    print('  power cycle:', summary(p))
    s.restore(st)
    s.press('fn'); s.run_ms(40); s.tap('f5'); s.release(); s.run_ms(300)
    print('  then Fn+F5 (brightness, saves page 0x8000): flash 0x800E =', s.flash(0x800E, 1).hex())
    p = s.power_cycle(); p.run_ms(3500)
    print('  power cycle:', summary(p))
    s = fresh(image(path, x9000=[0, 0, 1, 1, 1, 0, 2, 0, 2]))
    print('boot with page 0x9000 bytes 2..4 = 1:', summary(s))


def press_capture(s, slot, ent, hold=120):
    s.uc.mem_write(0x9400 + slot, bytes(ent))
    s.poke(0x20000058, 0, 0, 0, 0, 0, 0)
    n0 = len(s.uart_tx)
    s.press('a'); s.run_ms(hold)
    r = dict(boot=s.b(0x20000099, 8).hex(), flags=s.b(0x20000058, 6).hex(), cons=s.b(0x20000075, 2).hex(),
             sys=s.b(0x20000071, 1).hex(), mouse=s.b(0x2000008D, 5).hex(), ven=s.b(0x20000080, 4).hex())
    n1 = len(s.uart_tx)
    s.release(); s.run_ms(150)
    r['tx_press'] = [f for _, f in tx(s, n0)][:n1 - n0]
    r['tx_release'] = [f for _, f in tx(s, n1)]
    r['flash_ops'] = len(s.flash_log)
    r['side'] = 'ui=%d S=%s os=%d' % (s.u8(0x200001D9), s.b(0x20000144, 3).hex(), s.u8(0x2000004C))
    return r


def sec_keys(path, codes=None):
    print('# Remapped key "a" (keymap page 0x9400 slot of matrix col 1 row 3), what goes out')
    img = image(path, x8001=[19], x963C=[0, 0, 0xAA, 0x55])
    slot = img[0x1462C + 1 * 8 + 3] * 4
    ents = [[2, 0, c, 0] for c in (codes or range(0x78, 0x100))]
    ents += [[1, 1, 1, 0], [1, 1, 2, 0], [1, 3, 1, 0], [1, 3, 0xFF, 0], [1, 2, 5, 0], [3, 0xE9, 0, 0], [3, 0x23, 2, 0],
             [4, 1, 0, 0], [4, 0x81, 0, 0], [5, 2, 9, 0], [5, 3, 0, 0], [7, 0x0B, 0x08, 0x0F], [7, 0, 0, 0]]
    for link in (0, 2):
        print('## link mode %d (%s)' % (link, 'USB: RAM report buffers' if not link else '2.4G: UART frames'))
        s = fresh(image(path, x8001=[19], x963C=[0, 0, 0xAA, 0x55], x800A=[link]), link=link)
        st = s.snapshot()
        for e in ents:
            s.restore(st)
            r = press_capture(s, slot, e)
            if link:
                print('%s: press %s | release %s | %s flash=%d' % (bytes(e).hex(), r['tx_press'], r['tx_release'], r['side'], r['flash_ops']))
            else:
                print('%s: boot=%s flags(58..5D)=%s cons=%s sys=%s mouse=%s ven=%s | %s flash=%d' % (
                    bytes(e).hex(), r['boot'], r['flags'], r['cons'], r['sys'], r['mouse'], r['ven'], r['side'], r['flash_ops']))
    print('## kind 7 timing (USB): boot-report byte 2 writes')
    s = fresh(img)
    s.uc.mem_write(0x9400 + slot, bytes([7, 0x0B, 0x08, 0x0F]))
    s.watch(0x2000009B)
    for hold in (30, 600):
        s.watch_log = []
        s.press('a'); s.run_ms(hold); s.release(); s.run_ms(400)
        print('held %d ms:' % hold, [(round(t), '%02x' % v) for t, _, _, _, v in s.watch_log])


def sec_radio(path):
    print('# Radio 0x81 config frames (2.4G, link up): reply, flash effect, RAM effect')
    s = fresh(image(path, x8001=[19], x800A=[2]), link=2)
    st = s.snapshot()
    base = s.flash(0, 0x40000)
    d28 = bytes(range(1, 29))
    cases = [
        ('02 device info', frame(0x02, 0x1C, 0)), ('02 bad outer sum', frame(0x02, 0x1C, 0, bad=True)),
        ('03 key slot 5', frame(0x03, 5, 0, bytes([2, 0, 5, 0]))), ('03 key slot 143', frame(0x03, 0x8F, 0, bytes([2, 0, 5, 0]))),
        ('03 key slot 255', frame(0x03, 0xFF, 0, bytes([2, 0, 5, 0]))), ('0D Fn key slot 5', frame(0x0D, 5, 0, bytes([2, 0, 5, 0]))),
        ('05 lighting mode 3', frame(0x05, 0x10, 0, bytes([3, 0xFF, 0, 0, 0, 0, 0, 0, 4, 3]))),
        ('05 lighting mode 0x20', frame(0x05, 0x10, 0, bytes([0x20, 1, 2, 3, 0, 0, 0, 0, 4, 3]))),
        ('07 settings', frame(0x07, 0x1C, 0, bytes([0, 0, 1, 1, 1, 1, 3, 0, 4]))),
        ('09 macros chunk 0', frame(0x09, 0x1C, 0, d28)), ('09 macros chunk 109', frame(0x09, 0x1C, 109, d28)),
        ('09 macros chunk 146', frame(0x09, 0x1C, 146, d28)),
        ('0B music bars', frame(0x0B, 0x1C, 0, bytes([6, 0, 0] + [3] * 15))),
        ('0C clock, no 5A', frame(0x0C, 0x1C, 0, bytes([0, 0, 0x26, 0x12, 0x21, 0x10, 0x20, 0x30]))),
        ('0C clock with 5A', frame(0x0C, 0x1C, 0, bytes([0, 0, 0x5A, 0x26, 0x12, 0x21, 0x10, 0x20, 0x30]))),
        ('10 base keymap chunk 0', frame(0x10, 0x1C, 0, d28)), ('10 base keymap chunk 36', frame(0x10, 0x1C, 36, d28)),
        ('12 Fn keymap chunk 20', frame(0x12, 0x1C, 20, d28)), ('12 Fn keymap chunk 36', frame(0x12, 0x1C, 36, d28)),
        ('14 per-key chunk 0', frame(0x14, 0x1C, 0, d28)), ('14 per-key chunk 182', frame(0x14, 0x1C, 182, d28)),
        ('20 battery', frame(0x20, 0x1C, 0)), ('1F (zero keymaps)', frame(0x1F, 0x1C, 0)),
        ('0F (reset, 4 s)', frame(0x0F, 0x1C, 0)), ('33 unknown', frame(0x33, 0x1C, 0)), ('FF unknown', frame(0xFF, 0x1C, 0)),
    ]
    for name, fr in cases:
        s.restore(st)
        s.inject(fr)
        err = ''
        try:
            s.run_ms(4000 if name.startswith('0F') else 400)
        except Exception as ex:     # a wiped code page makes the CPU run 0xFF bytes
            err = 'EMULATION STOPPED: %s at t=%.0f ms' % (ex, s.t_ms)
        ers = sorted(set('0x%X' % a for _, k, a in s.flash_log if k == 'erase'))
        print('%-24s reply %s %s' % (name, [f for _, f in tx(s)], err))
        print('%24s erased %s; %s' % ('', ers, page_diff(base, s.flash(0, 0x40000), 0x7000, 0xC000)))
        print('%24s %s' % ('', summary(s)))


def chunk(i):
    return frame(0x80 | (i >> 16), i & 255, (i >> 8) & 255, bytes([i & 255]) * 28)


def sec_stuck(path):
    print('# Partial radio image upload (7F total 10, chunks 0..3), then ...')
    s = fresh(image(path, x800A=[2]), link=2)

    def st(label):
        print('%-34s ui=%2d IRQ19=%d linkup=%d idle[0x100]=%d done/total=%d/%d' % (
            label, s.u8(0x200001D9), (s.nvic_en >> 19) & 1, s.u8(0x200000EB), int.from_bytes(s.b(0x20000100, 4), 'little'),
            int.from_bytes(s.b(0x200000D0, 4), 'little'), int.from_bytes(s.b(0x200000D4, 4), 'little')))
    s.inject(frame(0x7F, 3, 0, bytes([1, 10, 0, 0]))); s.run_ms(300)
    for i in range(4):
        s.inject(chunk(i)); s.run_ms(40)
    st('stuck')
    base = s.snapshot()
    n0 = len(s.uart_tx)
    s.press('a'); s.run_ms(200)
    print('  key "a" while stuck: boot report', s.b(0x20000099, 8).hex(), 'TX', tx(s, n0))
    s.release(); s.run_ms(30000); st('  +30 s idle')
    for label, act in (
            ('5B 31 (pairing)', lambda: (s.inject(ev(0x5B, 0x31)), s.run_ms(2000))),
            ('5B 31 then 5B 32', lambda: (s.inject(ev(0x5B, 0x31)), s.run_ms(2000), s.inject(ev(0x5B, 0x32)), s.run_ms(1000))),
            ('Fn+R (2.4G mode key)', lambda: (s.press('fn'), s.run_ms(40), s.press('r'), s.run_ms(100), s.release(), s.run_ms(1000))),
            ('chunks 4..9', lambda: [(s.inject(chunk(i)), s.run_ms(40)) for i in range(4, 10)] + [s.run_ms(500)]),
            ('only the last chunk (9)', lambda: (s.inject(chunk(9)), s.run_ms(500))),
            ('new 7F total 2 + chunks 0..1', lambda: (s.inject(frame(0x7F, 3, 0, bytes([1, 2, 0, 0]))), s.run_ms(300),
                                                      [(s.inject(chunk(i)), s.run_ms(40)) for i in range(2)], s.run_ms(500))),
            ('sleep and wake (idle set to 3 s)', lambda: (s.uc.mem_write(0x20000100, (30).to_bytes(4, 'little')), s.run_ms(6000))),
            ('Fn+Esc factory reset (hold 3.5 s)', lambda: (s.press('fn'), s.run_ms(40), s.press('esc'), s.run_ms(3500),
                                                           s.release(), s.run_ms(4000)))):
        s.restore(base)
        act()
        st('then ' + label)


def sec_leds(path):
    print('# Indicator LEDs (effect off, so only the overrides light); PWM R/G/B per LED')
    LEDS = {0x2B: 'Q', 0x2C: 'W', 0x2D: 'E', 0x2E: 'R', 0x3F: 'Caps', 0x6A: 'LWin', 0x73: 'Fn'}

    def show(s, name, l0, limit=10):
        last, ch = None, []
        for t, v in s.led_log[l0:]:
            k = tuple('%s=%02x%02x%02x' % (LEDS[n], *x) for n, x in zip(s.led_trace, v) if any(x))
            if k != last:
                ch.append((round(t - s.led_log[l0][0]), k)); last = k
        print('%-40s %s%s' % (name, ch[:limit], ' ... %d changes' % len(ch) if len(ch) > limit else ''))
    for link, slot in ((1, 1), (2, 1)):
        s = fresh(image(path, x8001=[19], x800A=[link], x800B=[slot]), up=False, ms=4000)
        s.led_trace = list(LEDS)
        for name, act, ms in (
                ('5B 32 link up', lambda: s.inject(ev(0x5B, 0x32)), 1000),
                ('mode key (Fn+W / Fn+R) short', lambda: (s.press('fn'), s.run_ms(40), s.press((2, 2) if link == 1 else 'r'),
                                                          s.run_ms(80), s.release()), 14000),
                ('5B 31 pairing', lambda: s.inject(ev(0x5B, 0x31)), 3000),
                ('5B 32 link up', lambda: s.inject(ev(0x5B, 0x32)), 1000),
                ('5B 21 (no visible blink expected)', lambda: s.inject(ev(0x5B, 0x21)), 2000),
                ('5B 23', lambda: s.inject(ev(0x5B, 0x23)), 500),
                ('5B 33 link lost', lambda: s.inject(ev(0x5B, 0x33)), 1500)):
            l0 = len(s.led_log); n0 = len(s.uart_tx)
            act(); s.run_ms(ms)
            show(s, 'link %d: %s' % (link, name), l0)
            print('%40s TX %s' % ('', tx(s, n0)[:6]))
    s = fresh(image(path, x8001=[19], x9005=[1]))
    s.led_trace = list(LEDS)
    for name, act, ms in (
            ('host Caps bit 500 ms', lambda: (s.poke(0x200012EC, 2), s.run_ms(500), s.poke(0x200012EC, 0)), 300),
            ('Fn+LGui (Win lock)', lambda: (s.press('fn'), s.run_ms(40), s.tap('lgui'), s.release()), 500),
            ('Fn+LGui again (Win lock off)', lambda: (s.press('fn'), s.run_ms(40), s.tap('lgui'), s.release()), 500),
            ('tap Fn once, Fn latch enabled (0x9005=1)', lambda: s.tap('fn'), 2500),
            ('tap Fn again (latch off)', lambda: s.tap('fn'), 500)):
        l0 = len(s.led_log)
        act(); s.run_ms(ms)
        show(s, name, l0)


def sec_volume(path):
    print('# Menu item 7 "Volume" driven with the real keys (Fn+= x7, Fn+Enter, hold Fn+=)')
    from unicorn.arm_const import UC_ARM_REG_R0
    for link in (0, 2):
        s = fresh(image(path, x800A=[link]), link=link)
        s.poke(0x200001D9, 1); s.run_ms(200)
        evs = []
        s.uc.hook_add(4, lambda uc, a, sz, u: evs.append((round(s.t_ms), '%02X' % (uc.reg_read(UC_ARM_REG_R0) & 0xFF))),
                      begin=0xF092, end=0xF092)

        def fn(key, hold=80):
            s.press('fn'); s.run_ms(40); s.press(key); s.run_ms(hold); s.release(key); s.run_ms(40); s.release(); s.run_ms(150)
        for _ in range(7):
            fn('eq')
        fn('enter')
        print('link %d: ui state %d, cursor %d' % (link, s.u8(0x200001D9), s.u8(0x200001D4 + 7)))
        n0 = len(s.uart_tx); evs.clear(); t0 = s.t_ms
        s.press('fn'); s.run_ms(40); s.press('eq'); s.run_ms(1000)
        print('  held 1 s: consumer buffer 0x74 = %s, pending [0x5A] = %d' % (s.b(0x20000074, 3).hex(), s.u8(0x2000005A)))
        s.release('eq'); s.run_ms(100); s.release(); s.run_ms(300)
        print('  released: 0x74 = %s; TX %s' % (s.b(0x20000074, 3).hex(), [(round(t - t0), f) for t, f in tx(s, n0)]))
        print('  draw events while held:', [(t - round(t0), e) for t, e in evs][:12])
        fn('enter')
        print('  Fn+Enter: ui state %d, cursor %d' % (s.u8(0x200001D9), s.u8(0x200001D4 + 7)))


def sec_watch(path):
    print('# Write watch over a mixed session (USB and BT, keys, menu, link events, sleep)')
    W = [(0x2000010E, None), (0x20000009, None), (0x200000E4, None), (0x200000FA, 0x200000FB), (0x2000010C, 0x2000010D),
         (0x200000AE, None)]
    for link in (0, 1):
        s = Session(image(path, x800A=[link]))
        s.auto_ack = True
        for lo, hi in W:
            s.watch(lo, hi)
        s.boot(); s.run_ms(3500)
        if link:
            s.inject(ev(0x5B, 0x32)); s.run_ms(500)
        for k in ('a', 'b', 'space', 'caps', 'lshift'):
            s.tap(k)
        s.press('fn'); s.run_ms(40); s.tap('eq'); s.tap('eq'); s.tap('enter'); s.tap('enter'); s.release(); s.run_ms(300)
        for e in (0x21, 0x22, 0x23, 0x33, 0x31, 0x32):
            if link:
                s.inject(ev(0x5B, e)); s.run_ms(800)
        s.uc.mem_write(0x20000100, (20).to_bytes(4, 'little')); s.run_ms(4000)
        s.tap('a'); s.run_ms(1000)
        wl = [(t, hex(pc), hex(a), v) for t, pc, a, _, v in s.watch_log if t > 0]
        c10c = [w for w in wl if w[2] in ('0x2000010c', '0x2000010d')]
        print('link %d, %.0f ms simulated (t=0 C-runtime init writes not listed)' % (link, s.t_ms))
        print('  [0x10C] writes: %d, all at pc %s, first %s, last %s' % (
            len(c10c), sorted(set(w[1] for w in c10c)), c10c[:1], c10c[-1:]))
        print('  other watched writes:', [w for w in wl if w not in c10c][:30])
        print('  link frames:', tx(s)[:8])


SECTIONS = dict(reset=sec_reset, locks=sec_locks, keys=sec_keys, radio=sec_radio, stuck=sec_stuck, leds=sec_leds,
                volume=sec_volume, watch=sec_watch)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    which = sys.argv[2:] or ['all']
    for name, fn in SECTIONS.items():
        if 'all' in which or name in which:
            fn(sys.argv[1])
            print()


if __name__ == '__main__':
    main()
