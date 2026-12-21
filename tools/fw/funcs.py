#!/usr/bin/env python3
"""Function summary for the ND75 V1.03 image (static).

Function starts = vector-table entries + every `bl` target + every `push {..,lr}`
that follows a return/branch. A function runs to the next start (or segment end).
For each function: size, callers, callees, and the RAM / peripheral / flash-page
addresses it reaches through literal pools (R = load, W = store, L = literal only,
e.g. a pointer passed on). Uses the same register tracking as xref.py.

usage: python3 -I funcs.py IMG [ADDR ...]      summary of the given functions
       python3 -I funcs.py IMG --list           all starts with size and #callers
       python3 -I funcs.py IMG --callers ADDR   who calls ADDR (bl only)
"""
import struct
import sys
from collections import defaultdict

from capstone import CS_ARCH_ARM, CS_MODE_THUMB, Cs
from capstone.arm import ARM_OP_IMM, ARM_OP_MEM, ARM_OP_REG, ARM_REG_PC, ARM_REG_R0, ARM_REG_R3

SEGS = [(0xC0, 0x7000), (0x7800, 0x8000), (0x8C00, 0x8F80), (0xB000, 0x14390)]
DATA = [(0x6FE4, 0x7000), (0x7FD6 + 0x10, 0x7FFE)]   # known data inside code segments


def seg_of(a):
    for s in SEGS:
        if s[0] <= a < s[1]:
            return s
    return None


def disasm_all(img):
    md = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
    md.detail = True
    md.skipdata = True
    out = []
    for a0, a1 in SEGS:
        out.extend(md.disasm(img[a0:a1], a0))
    return out


def analyse(img):
    ins = disasm_all(img)
    starts = set()
    calls = defaultdict(set)      # callee -> callers (instruction addresses)
    for k in range(1, 48):
        v = struct.unpack('<I', img[4 * k:4 * k + 4])[0]
        if v & 1 and seg_of(v & ~1):
            starts.add(v & ~1)
    prev_end = True
    for i in ins:
        m = i.mnemonic
        if m == 'bl':
            t = i.operands[0].imm
            if seg_of(t):
                starts.add(t)
                calls[t].add(i.address)
        if m == 'push' and 'lr' in i.op_str and prev_end:
            starts.add(i.address)
        prev_end = (m in ('b', 'bx') or (m == 'pop' and 'pc' in i.op_str) or i.id == 0)
    return ins, sorted(starts), calls


def func_of(starts, a):
    import bisect
    k = bisect.bisect_right(starts, a) - 1
    return starts[k] if k >= 0 else None


def refs(img, ins, lo, hi):
    """literal-based accesses inside [lo,hi)."""
    res = []
    regs, imm = {}, {}
    for i in ins:
        if not (lo <= i.address < hi):
            continue
        m = i.mnemonic
        if i.id == 0:
            regs.clear(); imm.clear(); continue
        ops = i.operands
        if m in ('bl', 'blx'):
            for r in range(ARM_REG_R0, ARM_REG_R3 + 1):
                regs.pop(r, None); imm.pop(r, None)
            continue
        if m.startswith('b') and m != 'bics':
            if m == 'bx':
                regs.clear(); imm.clear()
            elif m == 'b':
                for r in range(ARM_REG_R0, ARM_REG_R3 + 1):
                    regs.pop(r, None); imm.pop(r, None)
            continue
        if m == 'pop':
            if 'pc' in i.op_str:
                regs.clear(); imm.clear()
            continue
        if m.startswith('ldr') and len(ops) == 2 and ops[1].type == ARM_OP_MEM and ops[1].mem.base == ARM_REG_PC:
            ea = ((i.address + 4) & ~3) + ops[1].mem.disp
            v = struct.unpack('<I', img[ea:ea + 4])[0]
            regs[ops[0].reg] = v; imm.pop(ops[0].reg, None)
            res.append(('L', v, i.address))
            continue
        if m in ('movs', 'mov') and len(ops) == 2:
            if ops[1].type == ARM_OP_IMM:
                imm[ops[0].reg] = ops[1].imm; regs.pop(ops[0].reg, None)
            elif ops[1].reg in regs:
                regs[ops[0].reg] = regs[ops[1].reg]
            else:
                regs.pop(ops[0].reg, None); imm.pop(ops[0].reg, None)
            continue
        if m == 'lsls' and len(ops) == 3 and ops[2].type == ARM_OP_IMM and ops[1].reg in imm:
            imm[ops[0].reg] = (imm[ops[1].reg] << ops[2].imm) & 0xffffffff
            regs[ops[0].reg] = imm[ops[0].reg]
            continue
        if m in ('adds', 'subs') and len(ops) == 2 and ops[1].type == ARM_OP_IMM and ops[0].reg in regs:
            regs[ops[0].reg] += ops[1].imm if m == 'adds' else -ops[1].imm
            continue
        if m in ('adds', 'subs') and len(ops) == 3 and ops[2].type == ARM_OP_IMM and ops[1].reg in regs:
            regs[ops[0].reg] = regs[ops[1].reg] + (ops[2].imm if m == 'adds' else -ops[2].imm)
            continue
        if (m.startswith('str') or m.startswith('ldr')) and len(ops) >= 2 and ops[-1].type == ARM_OP_MEM \
                and ops[-1].mem.index == 0 and ops[-1].mem.base in regs:
            ea = (regs[ops[-1].mem.base] + ops[-1].mem.disp) & 0xffffffff
            res.append(('W' if m.startswith('str') else 'R', ea, i.address))
            if m.startswith('ldr'):
                regs.pop(ops[0].reg, None); imm.pop(ops[0].reg, None)
            continue
        if m in ('cmp', 'cmn', 'tst', 'push', 'nop', 'cpsid', 'cpsie', 'dsb', 'isb', 'wfi') or m.startswith('str'):
            continue
        if ops and ops[0].type == ARM_OP_REG:
            regs.pop(ops[0].reg, None); imm.pop(ops[0].reg, None)
    return res


def interesting(v):
    return (0x20000000 <= v < 0x20004000) or (0x40000000 <= v < 0x40070000) or \
        (0xE000E000 <= v < 0xE000F000) or (0x7000 <= v < 0xB000) or (0x14390 <= v < 0x1A000)


def main():
    img = open(sys.argv[1], 'rb').read()
    ins, starts, calls = analyse(img)
    ends = {}
    for k, s in enumerate(starts):
        seg = seg_of(s)
        e = starts[k + 1] if k + 1 < len(starts) else seg[1]
        ends[s] = min(e, seg[1])
    if len(sys.argv) > 2 and sys.argv[2] == '--list':
        for s in starts:
            print(f"{s:#07x} {ends[s] - s:5d} callers={len(calls.get(s, ()))}")
        return
    if len(sys.argv) > 2 and sys.argv[2] == '--callers':
        t = int(sys.argv[3], 16)
        for c in sorted(calls.get(t, ())):
            print(f"{c:#07x} in {func_of(starts, c):#07x}")
        return
    for a in sys.argv[2:]:
        s = int(a, 16)
        f = func_of(starts, s)
        e = ends[f]
        callers = sorted({func_of(starts, c) for c in calls.get(f, ())})
        callees = sorted({i.operands[0].imm for i in ins if f <= i.address < e and i.mnemonic == 'bl'})
        print(f"== {f:#07x}..{e:#07x} ({e - f} B)")
        print("  callers:", ' '.join(f"{c:#x}" for c in callers) or '-')
        print("  callees:", ' '.join(f"{c:#x}" for c in callees) or '-')
        acc = defaultdict(set)
        for k, v, at in refs(img, ins, f, e):
            if interesting(v):
                acc[v].add(k)
        for v in sorted(acc):
            print(f"  {''.join(sorted(acc[v])):3} {v:#010x}")


if __name__ == '__main__':
    main()
