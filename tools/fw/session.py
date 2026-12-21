#!/usr/bin/env python3
"""Long emulated sessions of the ND75 V1.03 firmware (offline, Unicorn).

Runs the real firmware from reset with the two interrupts that drive it, a
key-matrix model, the internal flash controller (FMC) and a UART TX log, so
that whole user stories (hold Fn+Esc for 3 s, toggle Win lock and power-cycle,
leave a stuck upload, ...) can be played and the RAM / flash effects watched.

Model (fast, instruction-count based; times are M):
* one "slice" = MAIN_INSNS main-line instructions, then the scan/LED timer
  ISR 0x611C (IRQ19) once; a slice is taken as SLICE_US = 150 us (the median
  measured by timing.py, docs/FIRMWARE_DECODE_3.md 6.3).
* SysTick 0x6F68 is delivered every 500 us of that virtual clock
  (24,000 cycles at 48 MHz, as timing.py).
* key matrix: as timing.py, a pressed (col, row) reads high on its row pin
  while the firmware drives that column ([0x2000017E]).
* FMC 0x40062000: +8 control (bit0 program, bit1 page erase, bit6 start),
  +0x10 address, +0xC data. Erase = 1 KB page to 0xFF, program = AND per word.
  Status +4 always reads "not busy, no error". Writes are logged.
* UART2 LSR reads 0x60 (THR empty). 0x13BDE (start of a UART frame) is logged
  with the whole frame; the byte-by-byte THRE ISR is not delivered, the frame
  is completed at once by setting the TX-ready byte R[0] = 1 (0x200000DC).
* USB is absent. Bus "suspended" [0xAC] is cleared each slice unless
  usb_present is False, so the wired loop does not enter suspend.
* Delay loops 0x7F78 / 0x7F4C return at once (emu.py), so busy-wait delays
  take no virtual time.

Nothing is sent anywhere. Analysis only. See docs/FIRMWARE_DECODE_4.md.

  python3 -I session.py FW.bin          # self-test: boot 3 s, print state
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import emu as E  # noqa: E402
from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_WRITE  # noqa: E402
from unicorn.arm_const import UC_ARM_REG_PC, UC_ARM_REG_LR, UC_ARM_REG_SP  # noqa: E402

FMC = 0x40062000
ROWS = [(E.P1, 14), (E.P1, 15), (E.P1, 19), (E.P3, 19), (E.P0, 19), (E.P0, 18)]
MAIN_INSNS = 4800
SLICE_US = 150.0
R = 0x200000DC
RXBUF, RXCNT, RXRDY = 0x200025EC, 0x2000025B, 0x2000025E

# matrix position (col, row) of some keys, from the base table 0x146D4[col*8+row]
KEY = {'esc': (0, 0), 'fn': (10, 5), 'lgui': (1, 5), 'caps': (0, 3), 'lalt': (2, 5),
       'tab': (0, 2), 'f4': (4, 0), 'q': (1, 2), 'r': (4, 2), 'del': (13, 0), 'a': (1, 3),
       'eq': (12, 1), 'minus': (11, 1), 'enter': (13, 3), 'hash': (12, 3), 'space': (6, 5),
       'f1': (1, 0), 'f5': (5, 0), 'f10': (10, 0), 'lctrl': (0, 5), 'lshift': (0, 4), 'b': (6, 4)}


class Session(E.Emu):
    def __init__(self, img, usb_present=True, verbose=False):
        super().__init__(img)
        self.img0 = bytes(img)
        self.t_us = 0.0
        self.next_tick = 500.0
        self.pressed = set()
        self.usb_present = usb_present
        self.verbose = verbose
        self.fmc_addr = 0
        self.flash_log = []          # (t_ms, kind, addr)
        self.uart_tx = []            # (t_ms, bytes)
        self.watch_log = []          # (t_ms, pc, addr, size, value)
        self.pc_marks = {}           # addr -> list of t_ms
        self.regs[0x40054014] = 0x60
        self.nvic_en = 0             # NVIC enabled lines (ISER / ICER writes)
        self.gate_irqs = True        # deliver IRQ19 / SysTick only when the firmware enabled them
        self.irq_log = []            # (t_ms, 'IRQ19 on/off' ...) transitions
        self.rxq = []                # module->MCU frames waiting to be delivered
        self.auto_ack = False        # answer every MCU frame with 61 0D 0A
        self.led_trace = None        # list of LED numbers to sample each SysTick
        self.led_log = []            # (t_ms, ((r, g, b), ...))
        self.uc.hook_add(UC_HOOK_CODE, self._tx_hook, begin=0x13BDE, end=0x13BDE)

    # ---------------------------------------------------------------- models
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
        if a == 0x40054014:
            return 0x60
        if a == FMC + 4:
            return 0
        if a == 0xE000E010:                 # SysTick CTRL: COUNTFLAG set, enable bits read back
            return 0x10000 | (self.regs.get(a, 0) & 7)
        return super().mmio_r(uc, off, size, base)

    def mmio_w(self, uc, off, size, val, base):
        a = base + off
        if a == 0xE000E100:
            self.nvic_en |= val
        elif a == 0xE000E180:
            self.nvic_en &= ~val
        if FMC <= a < FMC + 0x20:
            self.regs[a] = val
            r = a - FMC
            if r == 0x10:
                self.fmc_addr = val
            elif r == 0x0C:
                ad = self.fmc_addr & ~3
                if ad < E.FLASH_SIZE:
                    old = struct.unpack('<I', uc.mem_read(ad, 4))[0]
                    uc.mem_write(ad, struct.pack('<I', old & val))
                    self.flash_log.append((self.t_ms, 'prog', ad))
                self.fmc_addr += 4
            elif r == 0x08 and val & 0x40 and val & 2:
                pg = self.fmc_addr & ~0x3FF
                if pg < E.FLASH_SIZE:
                    uc.mem_write(pg, b'\xff' * 0x400)
                    self.flash_log.append((self.t_ms, 'erase', pg))
            return
        super().mmio_w(uc, off, size, val, base)

    def blit(self, x, y, w, h, ext):
        self.hle_log.append(('blit', round(self.t_ms), x, y, w, h, hex(ext)))
        self.uc.mem_write(0x20000258, b'\x01')      # DMA done

    def _tx_hook(self, uc, a, s, u):
        n = uc.mem_read(0x2000025D, 1)[0]
        f = bytes(uc.mem_read(0x2000260E, n))
        self.uart_tx.append((round(self.t_ms, 1), f))
        if self.auto_ack and f != b'\x61\x0d\x0a':
            self.rxq.append(b'\x61\x0d\x0a')

    def _mark(self, uc, a, s, u):
        self.pc_marks.setdefault(a, []).append(round(self.t_ms, 2))

    def _w(self, uc, acc, a, size, val, u):
        self.watch_log.append((round(self.t_ms, 1), uc.reg_read(UC_ARM_REG_PC), a, size, val))

    # ---------------------------------------------------------------- API
    @property
    def t_ms(self):
        return self.t_us / 1000.0

    def watch(self, lo, hi=None):
        self.uc.hook_add(UC_HOOK_MEM_WRITE, self._w, begin=lo, end=(hi or lo))

    def mark(self, *addrs):
        for a in addrs:
            self.uc.hook_add(UC_HOOK_CODE, self._mark, begin=a, end=a)

    def boot(self):
        self.reset_boot()
        self.uc.reg_write(UC_ARM_REG_PC, self.pc0 & ~1)
        self.uc.reg_write(UC_ARM_REG_SP, self.sp0)

    def slice(self):
        uc = self.uc
        pc = uc.reg_read(UC_ARM_REG_PC)
        self.run(pc, 0xFFFFFFF0, MAIN_INSNS)
        if self.usb_present:
            uc.mem_write(0x200000AC, b'\x00')
        if uc.mem_read(R, 1)[0] == 0:
            uc.mem_write(R, b'\x01')         # previous UART frame "sent"
        if self.rxq and uc.mem_read(RXRDY, 1)[0] == 0:
            f = self.rxq.pop(0)
            uc.mem_write(RXBUF, f)
            uc.mem_write(RXCNT, bytes((len(f),)))
            uc.mem_write(RXRDY, b'\x01')
        irq19 = (self.nvic_en >> 19) & 1 or not self.gate_irqs
        st_on = (self.regs.get(0xE000E010, 0) & 3) == 3 or not self.gate_irqs
        state = (irq19, st_on)
        if not self.irq_log or self.irq_log[-1][1:] != state:
            self.irq_log.append((round(self.t_ms, 1),) + state)
        if irq19:
            self.regs[0x400060A8] = 1
            self.call_isr(0x611C, count=200000)
        self.t_us += SLICE_US
        while self.t_us >= self.next_tick:
            if st_on:
                self.call_isr(0x6F68, count=200000)
            self.ticks += 1
            self.next_tick += 500.0
            if self.led_trace and self.ticks % 4 == 0:
                self.led_log.append((self.t_ms, tuple(self.led(n) for n in self.led_trace)))

    def run_ms(self, ms):
        end = self.t_us + ms * 1000.0
        while self.t_us < end:
            self.slice()

    def press(self, *names):
        for n in names:
            self.pressed.add(KEY[n] if isinstance(n, str) else n)

    def release(self, *names):
        if not names:
            self.pressed.clear()
        for n in names:
            self.pressed.discard(KEY[n] if isinstance(n, str) else n)

    def tap(self, *names, hold_ms=60, gap_ms=60):
        self.press(*names)
        self.run_ms(hold_ms)
        self.release(*names)
        self.run_ms(gap_ms)

    def inject(self, *frames):
        """Queue module->MCU frames (3-byte events need their checksum)."""
        self.rxq.extend(bytes(f) for f in frames)

    def led(self, n):
        """PWM halfwords (R, G, B) of LED n (arrays 0x2000179C / 0x200018C2 / 0x200019E8)."""
        return tuple(struct.unpack('<H', self.uc.mem_read(a + 2 * n, 2))[0]
                     for a in (0x2000179C, 0x200018C2, 0x200019E8))

    def b(self, a, n=1):
        return bytes(self.uc.mem_read(a, n))

    def u8(self, a):
        return self.uc.mem_read(a, 1)[0]

    def poke(self, a, *vals):
        self.uc.mem_write(a, bytes(vals))

    def flash(self, a, n):
        return bytes(self.uc.mem_read(a, n))

    def snapshot(self):
        """In-process snapshot: RAM, flash, CPU context, MMIO registers, clocks."""
        uc = self.uc
        return dict(ram=bytes(uc.mem_read(E.SRAM_BASE, E.SRAM_SIZE)), fl=bytes(uc.mem_read(0, E.FLASH_SIZE)),
                    ctx=uc.context_save(), regs=dict(self.regs), gpio=dict(self.gpio), nvic=self.nvic_en,
                    t=(self.t_us, self.next_tick, self.ticks))

    def restore(self, st):
        uc = self.uc
        uc.mem_write(E.SRAM_BASE, st['ram'])
        uc.mem_write(0, st['fl'])
        uc.context_restore(st['ctx'])
        self.regs = dict(st['regs'])
        self.gpio = dict(st['gpio'])
        self.nvic_en = st['nvic']
        self.t_us, self.next_tick, self.ticks = st['t']
        self.pressed = set()
        self.rxq = []
        self.uart_tx = []
        self.flash_log = []
        self.watch_log = []
        self.pc_marks = {}

    def power_cycle(self):
        """Keep the internal flash, clear RAM and registers, boot again."""
        fl = bytes(self.uc.mem_read(0, E.FLASH_SIZE))
        n = Session(fl, usb_present=self.usb_present)
        n.t_us = self.t_us
        n.next_tick = self.t_us + 500.0
        n.auto_ack = self.auto_ack
        n.boot()
        return n


def summary(s):
    rd = s.u8
    return ('t=%.0f ms link[0xDE]=%d slot[0xDF]=%d linkup[0xEB]=%d os[0x4C]=%d winlock[0x4F]=%02X '
            'alt[0xB1]=%02X fnlatch[0xB7]=%d sleep[0xEE]=%d deb[0x51]=%d S[0..2]=%s ui=%d' % (
                s.t_ms, rd(0x200000DE), rd(0x200000DF), rd(0x200000EB), rd(0x2000004C), rd(0x2000004F),
                rd(0x200000B1), rd(0x200000B7), rd(0x200000EE), rd(0x20000051), s.b(0x20000144, 3).hex(),
                rd(0x200001D9)))


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    s = Session(open(sys.argv[1], 'rb').read())
    s.boot()
    s.run_ms(3000)
    print(summary(s))
    print('flash ops:', len(s.flash_log), 'uart frames:', [(t, f.hex(' ')) for t, f in s.uart_tx[:10]])


if __name__ == '__main__':
    main()
