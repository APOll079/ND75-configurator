#!/usr/bin/env python3
"""Render every ND75 V1.03 screen by running the firmware's own UI code in Unicorn.

usage:  python3 -I ui_emu.py FIRMWARE.bin OUTDIR [--scale 2] [--only NAME]

Boots the image with emu.py (same directory), then drives the real UI state
machine 0x10794 with input bytes (the ones Fn+=/Fn+-/Fn+Enter, the indicator
tick, the battery and charger code push) and runs the real draw-event pump
0xF0AA until its ring is empty. Text, numbers, rectangles and the Chinese and
ASCII fonts are drawn by the firmware itself into the 135x240 framebuffer.

PLACEHOLDERS: every bitmap the firmware streams from the keyboard's external
SPI flash (0x7BB0 BlitExt: backgrounds, icons, menu pictures, user pictures) is
NOT in the firmware image, so it is painted here as a hatched box in a colour
derived from its address and labelled with that address (6x12 firmware font).
Those boxes are invented stand-ins; only their position and size are real.

The RTC read (I2C, 0x13EA6 called from 0x7CDC) is replaced by fixed BCD bytes
(default 2026-12-20 10:24:37) so the clock digits are deterministic.
Nothing touches hardware or USB. See docs/FIRMWARE_UI_WIRELESS.md.
"""
import os, struct, sys, zlib, hashlib, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from emu import Emu, MAGIC_RET, LCD_W, LCD_H
from unicorn.arm_const import *

UI = 0x200001D4                 # UI struct; state byte UI+5 = 0x200001D9
UIQ = 0x200020D9                # 50-entry input ring, head UI+1, tail UI+2
DRQ, DR_HEAD, DR_TAIL = 0x20002075, 0x200001B8, 0x200001B9
LANG, LINK, SLOT, OSM = 0x200001DA, 0x200000DE, 0x200000DF, 0x2000004C
LOCKS = 0x20000174              # bit0 Num, bit1 Caps, bit3 Win-lock (indicator image)
CHG, FULL, BUCKET, PCT = 0x20000055, 0x20000056, 0x200000EC, 0x200000ED
DMA_IDLE = 0x20000258

FONT6 = 0x1552A                 # 6x12 ASCII font in the image (used for placeholder labels)


def bcd(v): return (v // 10) << 4 | (v % 10)


class UiEmu(Emu):
    def __init__(self, image, rtc=(2026, 12, 20, 10, 24, 37)):
        super().__init__(image)
        self.img = image
        self.rtc = rtc
        self.calls = []
        uc = self.uc
        prim = {0x7B4A: 'FillRect', 0x1301A: 'DrawAscii', 0x12D0E: 'DrawGb',
                0x1305E: 'DrawNumber', 0x12EAE: 'DrawChar'}
        for a, n in prim.items():
            uc.hook_add(4, self.prim_hook, begin=a, end=a, user_data=n)
        uc.hook_add(4, self.rtc_hook, begin=0x7CE4, end=0x7CE4)
        self.flash_writes = []
        uc.hook_add(4, self.save_hook, begin=0xDEEE, end=0xDEEE)
        uc.hook_add(4, self.ret_hook, begin=0x7FD6, end=0x7FD6)     # busy-wait delay
        self.regs[0x40054014] = 0x60     # UART LSR: THR empty / TEMT, so 0x13BDE does not spin
        self.uart_tx = []
        uc.hook_add(4, self.tx_hook, begin=0x13BDE, end=0x13BDE)
        self.events = []
        uc.hook_add(4, self.push_hook, begin=0xF092, end=0xF092)

    def ret_hook(self, uc, a, s, u):
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

    def tx_hook(self, uc, a, s, u):
        """0x13BDE starts a UART frame: byte 0 now, the rest from the THRE ISR (not
        delivered here). Record the whole frame [0x2000260E, len 0x2000025D]."""
        n = uc.mem_read(0x2000025D, 1)[0]
        self.uart_tx.append(bytes(uc.mem_read(0x2000260E, n)))

    def push_hook(self, uc, a, s, u):
        self.events.append(uc.reg_read(UC_ARM_REG_R0) & 0xFF)

    # ---- logging of the firmware's own primitives
    def prim_hook(self, uc, a, s, name):
        r = [uc.reg_read(x) for x in (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3)]
        sp = uc.reg_read(UC_ARM_REG_SP)
        st = struct.unpack('<IIII', uc.mem_read(sp, 16))
        if name == 'FillRect':
            self.calls.append('FillRect colour=%04X x0=%d y0=%d x1=%d y1=%d' % (r[0] & 0xFFFF, r[1], r[2], r[3], st[0]))
        elif name in ('DrawAscii', 'DrawGb'):
            raw = bytes(self.read_cstr(r[2]))
            txt = raw.decode('gb2312', 'replace') if name == 'DrawGb' else raw.decode('ascii', 'replace')
            self.calls.append('%s x=%d y=%d fg=%04X bg=%04X size=%d "%s"' % (name, r[0], r[1], r[3] & 0xFFFF, st[0] & 0xFFFF, st[1] & 0xFF, txt))
        elif name == 'DrawNumber':
            self.calls.append('DrawNumber x=%d y=%d value=%d digits=%d' % (r[0], r[1], r[2], r[3]))
        else:
            self.calls.append('DrawChar x=%d y=%d ch=%r fg=%04X bg=%04X size=%d transparent=%d half=%d' % (
                r[0], r[1], chr(r[2] & 0xFF), r[3] & 0xFFFF, st[0] & 0xFFFF, st[1] & 0xFF, st[2] & 0xFF, st[3] & 0xFF))

    def read_cstr(self, a):
        out = bytearray()
        while len(out) < 64:
            b = self.uc.mem_read(a + len(out), 1)[0]
            if b == 0: break
            out.append(b)
        return out

    def rtc_hook(self, uc, a, s, u):
        y, mo, d, h, mi, se = self.rtc
        # PCF8563 order from register 2: sec, min, hour, day, weekday, month, year
        uc.mem_write(0x20002630, bytes((bcd(se), bcd(mi), bcd(h), bcd(d), 0, bcd(mo), bcd(y % 100))))
        uc.reg_write(UC_ARM_REG_PC, 0x7CE8 | 1)

    def save_hook(self, uc, a, s, u):
        # internal-flash page write (page 0x8000) is not modelled: log and skip it
        self.flash_writes.append('SaveState 0xDEEE')
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

    # ---- placeholder for an external-flash bitmap
    def blit(self, x, y, w, h, ext):
        self.hle_log.append(('blit', x, y, w, h, hex(ext)))
        self.calls.append('BlitExt x=%d y=%d w=%d h=%d ext=0x%06X  [placeholder: not in firmware]' % (x, y, w, h, ext))
        hsh = hashlib.md5(b'%d' % ext).digest()
        base = ((hsh[0] >> 4) + 8, (hsh[1] >> 3) + 16, (hsh[2] >> 4) + 8)   # muted 5/6/5
        def c565(r, g, b): return (r << 11 | g << 5 | b)
        fill = c565(*base); hatch = c565(base[0] // 2, base[1] // 2, base[2] // 2); edge = 0xFFFF
        lcd = self.lcd
        for j in range(h):
            for i in range(w):
                if i == 0 or j == 0 or i == w - 1 or j == h - 1: v = edge
                elif (i + j) % 8 == 0: v = hatch
                else: v = fill
                self.px(x + i, y + j, v)
        label = '%06X' % ext
        if w >= 6 * len(label) + 2 and h >= 14:
            self.text(x + (w - 6 * len(label)) // 2, y + (h - 12) // 2 if h < 40 else y + 3, label, 0xFFFF, 0x0000)
        self.uc.mem_write(DMA_IDLE, b'\x01')

    def px(self, x, y, v):
        if 0 <= x < LCD_W and 0 <= y < LCD_H:
            o = (y * LCD_W + x) * 2
            self.lcd.fb[o] = v >> 8; self.lcd.fb[o + 1] = v & 255

    def text(self, x, y, s, fg, bg):
        for k, ch in enumerate(s):
            g = self.img[FONT6 + (ord(ch) - 0x20) * 12:][:12]
            for j in range(12):
                for i in range(6):
                    self.px(x + 6 * k + i, y + j, fg if (g[j] >> i) & 1 else bg)

    # ---- driving the firmware
    def call(self, fn, r0=None, count=20000000):
        regs = {UC_ARM_REG_LR: MAGIC_RET | 1}
        if r0 is not None: regs[UC_ARM_REG_R0] = r0
        self.call_at(fn, MAGIC_RET & ~1, count=count, regs=regs)

    def drain(self, limit=400):
        n = 0
        while n < limit:
            h, t = self.uc.mem_read(DR_HEAD, 2)
            if h == t: break
            self.uc.mem_write(DMA_IDLE, b'\x01')
            st = self.uc.mem_read(UI + 5, 1)[0]
            if st == 0xD: break                     # pump is gated off in state 13
            self.call(0xF0AA); n += 1
        return n

    def inp(self, *vals):
        for v in vals:
            self.call(0x10764, v)                   # PushUiInput (real)
            self.call(0x10794)                      # UI state machine, one input
            self.drain()

    def poke(self, addr, *vals): self.uc.mem_write(addr, bytes(vals))
    def peek(self, addr): return self.uc.mem_read(addr, 1)[0]

    def snap(self, path, scale=2):
        self.lcd.save_png(path, scale)
        c = self.calls; self.calls = []
        return c


def boot(image, slices=150):
    e = UiEmu(image)
    e.reset_boot(); e.uc.reg_write(UC_ARM_REG_PC, e.pc0 & ~1)
    e.run_slices(slices)
    # stop the main line here: from now on we only call UI routines directly
    e.uc.reg_write(UC_ARM_REG_SP, 0x20003F00)
    return e


def home(e, lang=1, link=0, slot=1, locks=0, bucket=4, pct=78, chg=0, full=0, osm=0):
    for a, v in ((LANG, lang), (LINK, link), (SLOT, slot), (LOCKS, locks), (BUCKET, bucket),
                 (PCT, pct), (CHG, chg), (FULL, full), (OSM, osm)):
        e.poke(a, v)
    e.poke(UI + 5, 1)                               # state 1 = home
    e.poke(UI + 1, 0, 0)                            # empty input ring
    e.poke(DR_HEAD, 0, 0)
    e.call(0x10148)                                 # DrawStatus (real): queues the home screen
    e.drain()


# ------------------------------------------------------------------ scenarios
R = 0x200000DC                  # radio/link state block (R+2 = link mode 0x200000DE)
RXBUF, RXCNT, RXRDY = 0x200025EC, 0x2000025B, 0x2000025E


def rx(e, data):
    """Hand one UART frame to the real parser (0x4448 -> 0x4818) as the RX ISR
    and the 2-tick idle timer (0x13BBA) would: bytes at 0x200025EC, count, ready."""
    e.poke(R, 0)                                # TX busy, so 0x4448 goes straight to RX
    e.uc.mem_write(RXBUF, bytes(data)); e.poke(RXCNT, len(data)); e.poke(RXRDY, 1)
    e.call(0x4448)
    e.drain()


class Shots:
    def __init__(self, image, out, scale):
        self.image, self.out, self.scale = image, out, scale
        self.index = []
        os.makedirs(out, exist_ok=True)

    def fresh(self, **kw):
        e = boot(self.image)
        home(e, **kw)
        e.calls = []; e.events = []
        return e

    def snap(self, e, name, note):
        p = os.path.join(self.out, name + '.png')
        calls = e.snap(p, self.scale)
        self.index.append((name, note, calls))
        e.events = []


def menu_to(e, cursor):
    """From home: Fn+= opens the menu at item 1, each further Fn+= moves on."""
    e.inp(8, 0xA)
    for _ in range(cursor - 1): e.inp(8, 0xA)


def select(e): e.inp(0xC, 0xD)                  # Fn+Enter press, release


def scenarios(s):
    E, C = 1, 0
    # 0: boot animation frame (state 0)
    e = boot(s.image); s.snap(e, '00_boot_frame', 'state 0 after boot: factory picture frame 0 from ext 0x290100')
    # 1: home / status screen variants
    for name, kw, note in (
            ('01_home_usb', dict(link=0), 'home (state 1), USB, battery bucket 4, 78 %, 2026-12-20 10:24:37'),
            ('01_home_24g', dict(link=2), 'home, 2.4G link icon'),
            ('01_home_bt1', dict(link=1, slot=1), 'home, BT slot 1 icon'),
            ('01_home_bt2', dict(link=1, slot=2), 'home, BT slot 2 icon'),
            ('01_home_bt3', dict(link=1, slot=4), 'home, BT slot 3 icon (any slot other than 1/2)'),
            ('01_home_locks_mac', dict(locks=0x0B, osm=1), 'home, Num + Caps + Win-lock on, OS mode 1 (Mac) icon'),
            ('01_home_charging', dict(chg=1, full=0, bucket=2, pct=40), 'home, charger present and not done: charging icon 0x289EC2'),
            ('01_home_full100', dict(chg=1, full=1, bucket=5, pct=100), 'home, charge done: level icon 5, 3-digit 100 %'),
            ('01_home_low', dict(bucket=0, pct=3), 'home, bucket 0, 3 %')):
        e = s.fresh(lang=E, **kw); s.snap(e, name, note)
    # 2: clock roll animation (seconds 37 -> 38), one snapshot per pump step
    e = s.fresh(lang=E)
    e.rtc = (2026, 12, 20, 10, 24, 38)
    e.call(0x7CDC)                                  # RtcRead: queues 0x4E (seconds changed)
    for k in range(4):
        h, t = e.uc.mem_read(DR_HEAD, 2)
        if h == t: break
        e.poke(DMA_IDLE, 1); e.call(0xF0AA)
        s.snap(e, '02_clock_roll_%d' % k, 'seconds 37 -> 38, draw-event 0x4E step %d' % k)
    # 3: menu, items 1..8, both languages
    for L in (E, C):
        for c in range(1, 9):
            e = s.fresh(lang=L); menu_to(e, c)
            s.snap(e, '03_menu_%s_item%d' % ('en' if L else 'cn', c), 'menu (state 2) cursor %d, language %s' % (c, 'EN' if L else 'CN'))
    # 4: connection chooser (menu item 1), selector 0..5
    for L in (E, C):
        e = s.fresh(lang=L); menu_to(e, 1); select(e)
        for k in range(6):
            if L == C and k: break
            s.snap(e, '04_conn_%s_sel%d' % ('en' if L else 'cn', k), 'connection chooser (state 8 sub 0), selector %d (0 USB, 1 2.4G, 2-4 BT1-3, 5 back)' % k)
            e.inp(8, 0xA)
    # 5: link screens from the chooser
    for L in (E, C):
        tag = 'en' if L else 'cn'
        # USB: cable prompt, then success (bus configured) or fail (5 s)
        for ok in (1, 0):
            e = s.fresh(lang=L, link=2); menu_to(e, 1); select(e)   # chooser opens on the current mode (2.4G)
            e.inp(9, 0xB); select(e)                               # back to selector 0 = USB
            if ok: s.snap(e, '05_usb_%s_prompt' % tag, 'chooser USB selected: event 0x40')
            e.uc.mem_write(0x200012E0, struct.pack('<I', ok))
            for _ in range(60):
                e.inp(0xE)
                if e.peek(UI + 0x10) == 4: break
            s.snap(e, '05_usb_%s_%s' % (tag, 'success' if ok else 'fail'), 'USB result after heartbeats: %s' % ('0x41 (bus configured)' if ok else '0x58 (not configured after 5 s)'))
        # 2.4G and BT1 linking, then success (link flag set) or fail (3 s)
        for sel, nm, link in ((1, '24g', 2), (2, 'bt1', 1), (3, 'bt2', 1), (4, 'bt3', 1)):
            for ok in (1, 0):
                if nm in ('bt2', 'bt3') and (not ok or L == C): continue
                e = s.fresh(lang=L); menu_to(e, 1); select(e)
                for _ in range(sel): e.inp(8, 0xA)
                select(e)
                if ok: s.snap(e, '05_%s_%s_linking' % (nm, tag), 'chooser %s selected: 0x42 header + "Linking"' % nm)
                e.inp(0xE)
                if ok and nm in ('24g', 'bt1'): s.snap(e, '05_%s_%s_anim' % (nm, tag), 'linking animation frame (0x51-0x53 BT, 0x54-0x56 2.4G)')
                for i in range(120):
                    if ok and i == 12: e.poke(0x200000EB, 1)     # module reported link up (5B 32)
                    e.inp(0xE)
                    if e.peek(UI + 0x10) == 4: break
                if nm in ('24g', 'bt1'):
                    s.snap(e, '05_%s_%s_%s' % (nm, tag, 'success' if ok else 'fail'), '%s result: %s' % (nm, '0x45 Success (link flag 0x200000EB set)' if ok else '0x44 Fail (30 animation steps of 300 ms, 9 s)'))
        # pairing: module frame 5B 31 while in BT mode shows the pairing screen
        for ok in (1, 0):
            e = s.fresh(lang=L, link=1, slot=2)
            rx(e, b'\x5b\x31\x8c')
            if ok: s.snap(e, '06_pair_%s_bt2' % tag, 'UART 5B 31 in BT mode: 0x48 + 0x46 "Pairing"')
            for i in range(700):
                if ok and i == 15: e.poke(0x200000EB, 1); e.poke(0x200000E0, 0)
                e.inp(0xE)
                if e.peek(UI + 0x10) == 4: break
            s.snap(e, '06_pair_%s_%s' % (tag, 'success' if ok else 'timeout'), 'pairing result: %s' % ('0x47 success' if ok else '0x43 timeout (word 0x20000104 = 600 heartbeats, 60 s)'))
    # 6: other menu items
    for L in (E, C):
        tag = 'en' if L else 'cn'
        e = s.fresh(lang=L); menu_to(e, 2); select(e)
        s.snap(e, '07_os_%s_opt0' % tag, 'OS mode (state 9), option 0 (Windows)'); e.inp(8, 0xA)
        s.snap(e, '07_os_%s_opt1' % tag, 'OS mode, option 1 (Mac)')
        e = s.fresh(lang=L); menu_to(e, 8); select(e)
        s.snap(e, '12_lang_%s_a' % tag, 'language (state 11) on entry'); e.inp(8, 0xA)
        s.snap(e, '12_lang_%s_b' % tag, 'language after Fn+= (toggled)')
    for L in (E,):
        tag = 'en'
        e = s.fresh(lang=L); e.poke(0x20000146, 10); menu_to(e, 3); select(e)
        for k in range(20):
            m = e.peek(0x20000146)
            if m in (10, 16, 3, 9, 19, 5): s.snap(e, '08_effect_%s_mode%02d' % (tag, m), 'effect (state 3), S[2] = %d' % m)
            e.inp(8, 0xA)
        e = s.fresh(lang=L); e.poke(0x20000146, 10); menu_to(e, 4); select(e)
        s.snap(e, '09_colour_%s_0' % tag, 'colour (state 4) on entry, swatch 0')
        e = s.fresh(lang=L); e.poke(0x20000146, 5); menu_to(e, 4); select(e); e.inp(8, 0xA)
        s.snap(e, '09_colour_%s_refused' % tag, 'colour with effect 5 (no colour): 0x62')
        for c, nm in ((5, 'brightness'), (6, 'speed')):
            e = s.fresh(lang=L); menu_to(e, c); select(e)
            s.snap(e, '10_%s_%s_entry' % (nm, tag), '%s (state %d) on entry' % (nm, c))
            e.inp(9, 0xB); s.snap(e, '10_%s_%s_down' % (nm, tag), '%s after Fn+-' % nm)
        e = s.fresh(lang=L); menu_to(e, 7); select(e)
        s.snap(e, '11_volume_%s' % tag, 'volume remote (state 10)')
        e.inp(8); e.inp(0xA, 0xE, 0xE)
        s.snap(e, '11_volume_%s_press' % tag, 'volume after Fn+= press and release (consumer 0xE9; blink pictures at 41,58)')
    # 7: user pictures (menu item 8, then Fn+=)
    e = s.fresh(lang=E); menu_to(e, 8); e.inp(8, 0xA)
    s.snap(e, '13_user_pictures', 'user pictures (state 12): frame from ext 0x740100')
    # 8: factory colour test (state 13): the pump is off, the state machine fills the panel itself
    e = s.fresh(lang=E)
    e.poke(UI + 5, 0xD); e.poke(UI + 4, 0)
    for k in range(4):
        e.inp(0)
        s.snap(e, '14_factory_test_%d' % k, 'factory test (state 13) after slideshow-timer input %d' % k)
    # 9: radio image upload LOADING screen (7F begin + 8x chunks) in 2.4G mode
    e = s.fresh(lang=E, link=2)
    def mframe(f32):
        b = b'\x81' + f32; return b + bytes((sum(b) & 0xFF,))
    def hframe(cmd, ln, chunk, data=b''):
        data = bytes(data) + b'\0' * (28 - len(data)); f = bytes((cmd, ln, chunk)) + data
        return f + bytes((sum(f) & 0xFF,))
    total = 2315
    rx(e, mframe(hframe(0x7F, 3, 0, bytes((1, total & 255, total >> 8, 0)))))
    for idx in (0, 1, 2, 1157):
        rx(e, mframe(hframe(0x80 | (idx >> 16), idx & 255, (idx >> 8) & 255, b'\0' * 28)))
        if idx in (1, 1157): s.snap(e, '15_loading_%d' % idx, 'radio 8x chunk %d of %d: LOADING screen' % (idx, total))
    return s.index


def main():
    import argparse
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('image'); ap.add_argument('out')
    ap.add_argument('--scale', type=int, default=2)
    ap.add_argument('--log', help='write the draw-call log of every screen here')
    a = ap.parse_args()
    img = open(a.image, 'rb').read()
    s = Shots(img, a.out, a.scale)
    idx = scenarios(s)
    lines = []
    for name, note, calls in idx:
        lines.append('== %s: %s' % (name, note))
        lines += ['   ' + c for c in calls]
    txt = '\n'.join(lines) + '\n'
    if a.log: open(a.log, 'w').write(txt)
    print('%d screens written to %s' % (len(idx), a.out))


if __name__ == '__main__':
    main()
