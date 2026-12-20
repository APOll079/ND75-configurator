#!/usr/bin/env python3
"""Emulate the UI draw-event producers (effect screen 0x10310, menu state 2) and print
the queued draw events (0xF092 is stubbed). usage: python3 -I draw_events.py IMG
See docs/FIRMWARE_RADIO_IMAGE.md section 5."""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from emu import Emu, MAGIC_RET
from unicorn.arm_const import *
img = open(sys.argv[1], 'rb').read()
e = Emu(img); uc = e.uc
ev = []
def push(uc, a, s, u):
    ev.append(uc.reg_read(UC_ARM_REG_R0)); uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)
uc.hook_add(4, push, begin=0xF092, end=0xF092)
uc.reg_write(UC_ARM_REG_SP, 0x20003F00)
def run(fn, setup):
    ev.clear()
    for a, v in setup: uc.mem_write(a, bytes((v,)))
    e.call_at(fn, MAGIC_RET & ~1, regs={UC_ARM_REG_LR: MAGIC_RET | 1, UC_ARM_REG_SP: 0x20003F00})
    return list(ev), hex(int.from_bytes(uc.mem_read(0x200001C0, 4), 'little'))
for L in (0, 1):
    for m in range(0x14):
        print('L=%d S[2]=%2d' % (L, m), run(0x10310, [(0x200001DA, L), (0x20000146, m)]))
UI = 0x200001D4; QBASE = 0x200020D9
def ui_step(state, inp, extra=()):
    uc.mem_write(QBASE, bytes((inp,)))
    uc.mem_write(UI + 1, bytes((1,))); uc.mem_write(UI + 2, bytes((0,)))
    uc.mem_write(UI + 5, bytes((state,)))
    return run(0x10794, list(extra))
print('--- state 2 menu: input 8 (next) from cursor c')
for L in (0, 1):
    for c in range(0, 10):
        evs, bg = ui_step(2, 8, [(UI + 7, c), (0x200001DA, L)])
        print('L=%d cursor %d -> %d events %s bg %s' % (L, c, uc.mem_read(UI + 7, 1)[0], evs, bg))
