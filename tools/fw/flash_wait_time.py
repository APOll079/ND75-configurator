#!/usr/bin/env python3
"""How long the external-flash wait 0x6E18 gives the chip before it goes on regardless (offline).

Cycle model of timing.py; the chip answers "busy" to every status read.
usage: python3 -I flash_wait_time.py IMG
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import timing as T  # noqa: E402

for ws in (0, 1):
    e = T.TEmu(open(sys.argv[1], 'rb').read(), ws=ws)
    T.boot(e, 300)
    e.xf.xfer = lambda tx: 1
    polls = []
    e.watch = {0x61E4}
    e.marks.clear()
    e.prev, t0 = None, e.cyc
    e.call_at(0x6E18, T.E.MAGIC_RET & ~1, count=50_000_000, regs={T.UC_ARM_REG_LR: T.E.MAGIC_RET | 1})
    n = len(e.marks)
    print(f'{ws} wait states: {n} polls, {(e.cyc - t0) / 48e6:.3f} s in all, {(e.cyc - t0) / 48 / n:.0f} us each')
