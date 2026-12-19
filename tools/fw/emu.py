#!/usr/bin/env python3
"""Offline emulator harness for the Chilkey ND75 firmware (SN32F290, Cortex-M0).

Usage:  python3 -I emu.py FIRMWARE.bin [--ticks N] [--out DIR] [--upload] ...
See README.md.  Never touches USB or hardware; only reads the image path given.
"""
import argparse, hashlib, os, struct, sys, zlib
from unicorn import *
from unicorn.arm_const import *

FLASH_SIZE = 0x40000
SRAM_BASE, SRAM_SIZE = 0x20000000, 0x4000        # SIZE UNVERIFIED
EXTFLASH_SIZE = 8 * 1024 * 1024
LCD_W, LCD_H = 135, 240
MAGIC_RET = 0x0FFFF000          # unmapped-by-design return trampoline (we map a page)


# --------------------------------------------------------------------- LCD
class ST7789:
    """Minimal ST7789 model: CASET/RASET/RAMWR window writes into a 135x240
    RGB565 framebuffer. Panel offset (52,40) of the 240x320 controller RAM is
    subtracted if the firmware programs it (see col_off/row_off)."""
    def __init__(self, col_off=52, row_off=40):
        self.fb = bytearray(LCD_W * LCD_H * 2)
        self.cmd = None; self.args = []
        self.xs, self.xe, self.ys, self.ye = 0, LCD_W - 1, 0, LCD_H - 1
        self.cx = self.cy = 0
        self.col_off, self.row_off = col_off, row_off
        self.pend = None
        self.cmd_log = []; self.pixels = 0; self.oob = 0
        self.madctl = 0; self.on = False; self.writes = 0

    def command(self, b):
        self.cmd = b; self.args = []; self.pend = None
        self.cmd_log.append(b)
        if b == 0x2C:
            self.cx, self.cy = self.xs, self.ys

    def data(self, b):
        c = self.cmd
        if c == 0x2A or c == 0x2B:
            self.args.append(b)
            if len(self.args) == 4:
                s = (self.args[0] << 8 | self.args[1]); e = (self.args[2] << 8 | self.args[3])
                if c == 0x2A: self.xs, self.xe = s, e
                else: self.ys, self.ye = s, e
        elif c == 0x36: self.madctl = b
        elif c == 0x2C:
            if self.pend is None: self.pend = b; return
            hi, lo = self.pend, b; self.pend = None
            self.put(hi, lo)

    def put(self, hi, lo):
        x = self.cx - self.col_off; y = self.cy - self.row_off
        if 0 <= x < LCD_W and 0 <= y < LCD_H:
            o = (y * LCD_W + x) * 2
            self.fb[o] = hi; self.fb[o + 1] = lo
            self.pixels += 1
        else: self.oob += 1
        self.cx += 1
        if self.cx > self.xe:
            self.cx = self.xs; self.cy += 1
            if self.cy > self.ye: self.cy = self.ys

    def rgb(self):
        out = bytearray()
        for i in range(0, len(self.fb), 2):
            v = self.fb[i] << 8 | self.fb[i + 1]
            r = (v >> 11) & 31; g = (v >> 5) & 63; b = v & 31
            out += bytes((r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2))
        return bytes(out)

    def save_png(self, path, scale=3):
        w, h, raw = LCD_W, LCD_H, self.rgb()
        if scale > 1:
            rows = []
            for y in range(h):
                row = b''.join(raw[(y*w+x)*3:(y*w+x)*3+3] * scale for x in range(w))
                rows += [row] * scale
            w, h = w * scale, h * scale
        else:
            rows = [raw[y*w*3:(y+1)*w*3] for y in range(h)]
        data = b''.join(b'\0' + r for r in rows)
        def chunk(t, d):
            c = struct.pack('>I', len(d)) + t + d
            return c + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
        png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0)) \
            + chunk(b'IDAT', zlib.compress(data, 6)) + chunk(b'IEND', b'')
        open(path, 'wb').write(png)


# ------------------------------------------------------------ external flash
class ExtFlash:
    """8 MB SPI NOR (0xFF erased). Commands: 03 read, 02 page program, 20 sector
    erase (4 KB), 52/D8 block erase, 06/04 WREN/WRDI, 05 RDSR (never busy),
    9F JEDEC id. Chip-select is the SPI0 CS line; we frame transactions on the
    CS GPIO edges."""
    def __init__(self):
        self.mem = bytearray(b'\xff' * EXTFLASH_SIZE)
        self.reset(); self.wel = False; self.log = []
    def reset(self):
        self.buf = []
    def cs_low(self): self.buf = []
    def cs_high(self):
        b = self.buf
        if b and b[0] in (0x20, 0x52, 0xD8) and len(b) >= 4:
            a = (b[1] << 16 | b[2] << 8 | b[3]) % EXTFLASH_SIZE
            n = {0x20: 0x1000, 0x52: 0x8000, 0xD8: 0x10000}[b[0]]
            a &= ~(n - 1); self.mem[a:a+n] = b'\xff' * n
            self.log.append(('erase', b[0], a))
        elif b and b[0] == 0x02 and len(b) >= 4:
            a = (b[1] << 16 | b[2] << 8 | b[3]) % EXTFLASH_SIZE
            page = a & ~0xff
            for i, v in enumerate(b[4:]):
                p = page + ((a + i) & 0xff)
                self.mem[p] &= v
            self.log.append(('prog', a, len(b) - 4))
        self.buf = []
    def xfer(self, tx):
        b = self.buf; b.append(tx); n = len(b)
        if b[0] == 0x03 and n >= 5:
            a = (b[1] << 16 | b[2] << 8 | b[3]) + (n - 5)
            return self.mem[a % EXTFLASH_SIZE]
        if b[0] == 0x05 and n >= 2: return 0x00
        if b[0] == 0x9F and n >= 2: return (0xEF, 0x40, 0x17)[min(n - 2, 2)]
        return 0xFF


# ---------------------------------------------------------------- emulator
P0, P1, P2, P3 = 0x40044000, 0x40046000, 0x40048000, 0x4004A000
SPI0, SPI1 = 0x40058000, 0x4001C000
EXT_CS = (P0, 13)        # external flash chip select (active low)
LCD_CS = (P1, 8)         # ST7789 chip select (active low)
LCD_DC = (P3, 14)        # ST7789 D/C (low = command); the notes call it "P2.14"


class Emu:
    def __init__(self, image, verbose=False):
        assert len(image) == FLASH_SIZE, 'image must be exactly 262144 bytes'
        self.verbose = verbose
        self.uc = uc = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        uc.mem_map(0, FLASH_SIZE); uc.mem_write(0, image)
        uc.mem_map(SRAM_BASE, SRAM_SIZE)
        uc.mem_map(MAGIC_RET & ~0xfff, 0x1000)
        uc.mem_write(MAGIC_RET & ~1, b'\x70\x47' * 4)
        self.lcd = ST7789(); self.xf = ExtFlash()
        self.regs = {}
        self.gpio = {P0: 0xFFFFFFFF, P1: 0xFFFFFFFF, P2: 0xFFFFFFFF, P3: 0xFFFFFFFF}
        self.rx = {SPI0: 0xFF, SPI1: 0xFF}
        self.hle_log = []
        self.nvic_pending = 0
        uc.mmio_map(0x40000000, 0x80000, self.mmio_r, 0x40000000, self.mmio_w, 0x40000000)
        uc.mmio_map(0xE000E000, 0x1000, self.mmio_r, 0xE000E000, self.mmio_w, 0xE000E000)
        self.sp0, self.pc0 = struct.unpack_from('<II', image, 0)
        self.ticks = 0
        self.hle_blit = True
        self.in_isr = False; self.isr_spi0 = 0
        uc.hook_add(UC_HOOK_CODE, self.code_hook, begin=0x7BB0, end=0x7BB0)
        # upload handler 0x3A34: 0x3A3E = chunk accepted, 0x3B0A = handler return
        self.up_started = self.up_done = False
        uc.hook_add(UC_HOOK_CODE, self.up_hook, begin=0x3A3E, end=0x3A3E, user_data=0)
        uc.hook_add(UC_HOOK_CODE, self.up_hook, begin=0x3B0A, end=0x3B0A, user_data=1)
        # leaf busy-wait delay loops (cycle counted): skip them, they only burn time
        for a in (0x7F78, 0x7F4C):
            uc.hook_add(UC_HOOK_CODE, self.skip_hook, begin=a, end=a)

    # -- GPIO
    def gpio_set(self, base, bit, high):
        old = (self.gpio[base] >> bit) & 1
        if high: self.gpio[base] |= 1 << bit
        else: self.gpio[base] &= ~(1 << bit)
        if (base, bit) == EXT_CS:
            if old and not high: self.xf.cs_low()
            elif not old and high: self.xf.cs_high()

    def pin(self, pb): return (self.gpio[pb[0]] >> pb[1]) & 1

    # -- MMIO
    def mmio_r(self, uc, off, size, base):
        a = base + off
        if base == 0xE000E000:
            if a == 0xE000E010: return 0x10000          # SysTick CTRL: COUNTFLAG always set
            return self.regs.get(a, 0)
        if (a & ~0x1fff) in self.gpio:
            r = a & 0x1fff
            if r == 0: return self.gpio[a & ~0x1fff] & 0xFFFF
            if r in (0x24, 0x28): return 0      # BSET/BCLR read as 0; firmware does ldr/orr/str on them
        for s in (SPI0, SPI1):
            if s <= a < s + 0x2000:
                r = a - s
                if r == 0x1C: return self.rx[s]
                if r == 0x0C: return 0x0006        # TX empty, RX not full, not busy
                return self.regs.get(a, 0)
        if a < 0x4000C000 and (a & 0xfff) == 0: return self.regs.get(a, 0) & ~2   # timer TMRCTRL.CRST self-clears
        if a == 0x40060008: return 0xFFFFFFFF          # SYS0 status: PLL/oscillators ready
        if a == 0x4006000C: return (self.regs.get(a, 0) & 7) << 4   # CLKSEL status mirrors request
        return self.regs.get(a, 0)

    def mmio_w(self, uc, off, size, val, base):
        a = base + off
        self.regs[a] = val
        if base != 0x40000000: return
        pb = a & ~0x1fff
        if pb in self.gpio:
            r = a & 0x1fff
            if r == 0x00: self.gpio[pb] = val
            elif r in (0x24, 0x28):                    # BSET / BCLR
                for bit in range(16):
                    if val >> bit & 1: self.gpio_set(pb, bit, r == 0x24)
            return
        if a == SPI1 + 0x1C: self.spi1_byte(val & 0xFF)
        elif a == SPI0 + 0x1C:
            self.isr_spi0 += self.in_isr
            self.rx[SPI0] = self.xf.xfer(val & 0xFF)

    def spi1_byte(self, b):
        self.rx[SPI1] = 0xFF
        if self.pin(LCD_CS): return          # not selected
        if self.pin(LCD_DC): self.lcd.data(b)
        else: self.lcd.command(b)

    def up_hook(self, uc, addr, size, which):
        if which == 0: self.up_started = True
        elif self.up_started: self.up_done = True

    def skip_hook(self, uc, addr, size, ud):
        uc.reg_write(UC_ARM_REG_R0, 0)
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

    # -- HLE for the DMA blit (0x7BB0): streams w*h RGB565 words from ext flash
    def code_hook(self, uc, addr, size, ud):
        if not self.hle_blit: return
        r = lambda n: uc.reg_read(n)
        x, y, w, h = r(UC_ARM_REG_R0), r(UC_ARM_REG_R1), r(UC_ARM_REG_R2), r(UC_ARM_REG_R3)
        sp = r(UC_ARM_REG_SP)
        ext = struct.unpack('<I', uc.mem_read(sp, 4))[0]
        # 0x7BB0 pushes 6 regs only after entry; at entry the 5th arg is [sp+0]
        self.blit(x, y, w, h, ext)
        uc.reg_write(UC_ARM_REG_PC, r(UC_ARM_REG_LR) & ~1 | 1)

    def blit(self, x, y, w, h, ext):
        self.hle_log.append(('blit', x, y, w, h, hex(ext)))
        lcd = self.lcd
        ox, oy = struct.unpack('<BB', self.uc.mem_read(0x200001AA, 2))
        lcd.command(0x2A); [lcd.data(v) for v in ((ox+x) >> 8, (ox+x) & 255, (ox+x+w-1) >> 8, (ox+x+w-1) & 255)]
        lcd.command(0x2B); [lcd.data(v) for v in ((oy+y) >> 8, (oy+y) & 255, (oy+y+h-1) >> 8, (oy+y+h-1) & 255)]
        lcd.command(0x2C)
        mem = self.xf.mem
        for i in range(w * h * 2):
            lcd.data(mem[(ext + i) % EXTFLASH_SIZE])

    # -- execution
    def run(self, pc, until, count=0, timeout=0):
        self.uc.emu_start(pc | 1, until, timeout, count)

    def reset_boot(self):
        self.uc.reg_write(UC_ARM_REG_SP, self.sp0)
        self.pc = self.pc0

    def call_isr(self, handler, count=200000):
        uc = self.uc
        regs = [UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_R4,
                UC_ARM_REG_R5, UC_ARM_REG_R6, UC_ARM_REG_R7, UC_ARM_REG_R8, UC_ARM_REG_R9,
                UC_ARM_REG_R10, UC_ARM_REG_R11, UC_ARM_REG_R12, UC_ARM_REG_SP, UC_ARM_REG_LR,
                UC_ARM_REG_XPSR]
        saved = [uc.reg_read(r) for r in regs]
        pc = uc.reg_read(UC_ARM_REG_PC)
        uc.reg_write(UC_ARM_REG_LR, MAGIC_RET | 1)
        self.in_isr = True
        try:
            self.run(handler & ~1, MAGIC_RET & ~1, count)
        finally:
            self.in_isr = False
            for r, v in zip(regs, saved): uc.reg_write(r, v)
            uc.reg_write(UC_ARM_REG_PC, pc)

    def systick(self):
        vec = struct.unpack_from('<I', self.uc.mem_read(0x3C, 4))[0]
        self.call_isr(vec)
        self.ticks += 1

    def run_slices(self, nslices, insns=20000, tick=True):
        """Run main-line code in slices; deliver one SysTick after each slice."""
        uc = self.uc
        for _ in range(nslices):
            pc = uc.reg_read(UC_ARM_REG_PC)
            self.run(pc, 0xFFFFFFF0, insns)       # stop on instruction count
            if tick: self.systick()
        return uc.reg_read(UC_ARM_REG_PC)

    # ---------------------------------------------------------------- 0x72 upload
    ST_BASE, CHUNK_BUF, CHUNK_FLAG = 0x200000B0, 0x20000298, 0x20000030
    def upload_begin(self, nchunks):
        """Run the dispatcher's 0x72 'begin' block (0x4280) the way the 04 72
        feature-report handler (0x3FD6) would reach it: r3 = 16-bit chunk count
        taken from the report ([0x1c]|[0x1d]<<8 of buffer 0x200012EC)."""
        uc = self.uc
        sp = uc.reg_read(UC_ARM_REG_SP) - 0x18
        uc.mem_write(sp + 0x14, struct.pack('<I', MAGIC_RET | 1))   # saved LR slot of the push {r3-r7,lr}
        self.call_at(0x4280, MAGIC_RET & ~1, regs={
            UC_ARM_REG_R1: 0x2000003C, UC_ARM_REG_R2: 0, UC_ARM_REG_R3: nchunks,
            UC_ARM_REG_R4: self.ST_BASE, UC_ARM_REG_R5: 0, UC_ARM_REG_R6: 1,
            UC_ARM_REG_R7: 5, UC_ARM_REG_SP: sp})

    def call_at(self, pc, until, count=2000000, regs=None):
        """Run from pc until 'until', preserving the interrupted context."""
        uc = self.uc
        rl = [UC_ARM_REG_R0 + i for i in range(13)] + [UC_ARM_REG_SP, UC_ARM_REG_LR, UC_ARM_REG_XPSR]
        saved = [uc.reg_read(r) for r in rl]; spc = uc.reg_read(UC_ARM_REG_PC)
        for r, v in (regs or {}).items(): uc.reg_write(r, v)
        try: self.run(pc, until, count)
        finally:
            for r, v in zip(rl, saved): uc.reg_write(r, v)
            uc.reg_write(UC_ARM_REG_PC, spc)

    def upload_chunk(self, data4k, max_slices=400):
        """Place one 4096-byte chunk in the RAM buffer and raise the 'chunk
        ready' flag exactly as the USB ISR does after its 64th 64-byte packet;
        then let the main loop run until the handler at 0x3A34 has returned."""
        assert len(data4k) == 4096
        self.uc.mem_write(self.CHUNK_BUF, bytes(data4k))
        self.uc.mem_write(self.CHUNK_FLAG, b'\x01')
        self.up_started = self.up_done = False
        for _ in range(max_slices):
            self.run_slices(1)
            if self.up_done: return True       # handler finished (not just started)
        return False

    def upload_image(self, payload, step=None):
        n = (len(payload) + 4095) // 4096
        payload = bytes(payload) + b'\xff' * (n * 4096 - len(payload))
        self.upload_begin(n)
        for i in range(n):
            ok = self.upload_chunk(payload[i*4096:(i+1)*4096])
            if step: step(i, n, ok)
            if not ok: raise RuntimeError('chunk %d not consumed' % i)
        return n


# -------------------------------------------------------------------- CLI
def test_frame():
    """One 256-byte header (zeros, real layout unknown) + 135x240 RGB565 test card
    (stored hi byte first, i.e. the byte order sent to the ST7789)."""
    out = bytearray(256)
    for y in range(LCD_H):
        for x in range(LCD_W):
            if x < 3 or y < 3 or x >= LCD_W - 3 or y >= LCD_H - 3: v = 0xFFFF
            elif y < 60: v = 0xF800 if x < 68 else 0x07E0
            elif y < 120: v = 0x001F if x < 68 else 0xFFE0
            else:
                g = x * 31 // (LCD_W - 1); h = y * 63 // (LCD_H - 1)
                v = g << 11 | h << 5 | (31 - g)
            out += bytes((v >> 8, v & 255))
    return bytes(out)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('image', help='firmware image path (262144 bytes)')
    ap.add_argument('--out', default='emu_out', help='output directory for PNGs')
    ap.add_argument('--boot-slices', type=int, default=150, help='main-loop slices (20k insns + 1 SysTick each)')
    ap.add_argument('--upload', metavar='FILE', help='inject a 0x72 upload of this raw payload (header+RGB565 frames)')
    ap.add_argument('--test-frame', action='store_true', help='inject a generated one-frame test card as a 0x72 upload')
    ap.add_argument('--extflash', metavar='FILE', help='preload the 8 MB external flash from a dump')
    ap.add_argument('-v', '--verbose', action='store_true')
    a = ap.parse_args()
    img = open(a.image, 'rb').read()
    if len(img) != FLASH_SIZE: sys.exit('image must be %d bytes' % FLASH_SIZE)
    os.makedirs(a.out, exist_ok=True)
    e = Emu(img, a.verbose)
    if a.extflash:
        d = open(a.extflash, 'rb').read(); e.xf.mem[:len(d)] = d[:EXTFLASH_SIZE]
    e.reset_boot(); e.uc.reg_write(UC_ARM_REG_PC, e.pc0 & ~1)
    pc = e.run_slices(a.boot_slices)
    print('booted: pc=0x%x ticks=%d lcd cmds=%s pixels=%d' % (pc, e.ticks, ' '.join('%02x' % c for c in e.lcd.cmd_log), e.lcd.pixels))
    p = os.path.join(a.out, 'boot.png'); e.lcd.save_png(p); print('wrote', p, 'fb sha1', hashlib.sha1(e.lcd.fb).hexdigest()[:12])
    payload = open(a.upload, 'rb').read() if a.upload else (test_frame() if a.test_frame else None)
    if payload is not None:
        def step(i, n, ok):
            if i in (0, n // 2): e.lcd.save_png(os.path.join(a.out, 'upload_%02d.png' % i))
        n = e.upload_image(payload, step)
        e.run_slices(a.boot_slices)
        wrote = e.xf.mem[0x740000:0x740000 + len(payload)] == payload
        print('uploaded %d chunks; ext flash 0x740000 matches payload: %s; last blits: %s' % (n, wrote, e.hle_log[-2:]))
        p = os.path.join(a.out, 'after_upload.png'); e.lcd.save_png(p); print('wrote', p, 'fb sha1', hashlib.sha1(e.lcd.fb).hexdigest()[:12])
    return e


if __name__ == '__main__':
    main()
