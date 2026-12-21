#!/usr/bin/env python3
"""RAM / peripheral cross-reference for the ND75 V1.03 image (static, no emulation).

Tracks registers loaded from literal pools (ldr rX,[pc,#n]) through movs/adds/subs
in straight-line code and reports every ldr*/str* whose effective address
(literal + immediate offset) falls in one of the requested ranges. Also reports
plain literal uses of the address (pointer passed to a call).

usage: python3 -I xref.py IMG ADDR[-END] [ADDR[-END] ...]
       addresses in hex; a range is inclusive of ADDR, exclusive of END.
Output: code address, R/W/LIT, width, effective address, stored immediate if known.

Limits: r4-r7 are kept across unconditional in-function branches, so a
hit after a join can be a false positive (check the listing). An address computed through a call, a register index (ldr r0,[r1,r2]) or a
loop is not seen. "No hit" therefore means "no literal-based access", not "never".
"""
import struct
import sys

from capstone import CS_ARCH_ARM, CS_MODE_THUMB, Cs
from capstone.arm import ARM_OP_IMM, ARM_OP_MEM, ARM_OP_REG, ARM_REG_PC, ARM_REG_R0, ARM_REG_R3

SEGS = [(0xC0, 0x7000), (0x7800, 0x8000), (0x8C00, 0x8F80), (0xB000, 0x14390)]


def parse(a):
    if '-' in a:
        x, y = a.split('-')
        return int(x, 16), int(y, 16)
    v = int(a, 16)
    return v, v + 1


def main():
    img = open(sys.argv[1], 'rb').read()
    rngs = [parse(a) for a in sys.argv[2:]]

    def hit(ea):
        return any(lo <= ea < hi for lo, hi in rngs)

    md = Cs(CS_ARCH_ARM, CS_MODE_THUMB)
    md.detail = True
    md.skipdata = True
    for a0, a1 in SEGS:
        regs, imm = {}, {}
        for ins in md.disasm(img[a0:a1], a0):
            m = ins.mnemonic
            if ins.id == 0:
                regs.clear(); imm.clear(); continue
            ops = ins.operands
            if m in ('bl', 'blx'):
                for r in range(ARM_REG_R0, ARM_REG_R3 + 1):
                    regs.pop(r, None); imm.pop(r, None)
                continue
            if m in ('b', 'bx', 'pop') or (m.startswith('b') and m not in ('bics',)):
                if m == 'bx' or (m == 'pop' and 'pc' in ins.op_str):
                    regs.clear(); imm.clear()
                elif m == 'b':
                    # keep r4-r7 across in-function jumps (callee-saved bases are
                    # usually loaded once per function); r0-r3 are dropped
                    for r in range(ARM_REG_R0, ARM_REG_R3 + 1):
                        regs.pop(r, None); imm.pop(r, None)
                continue
            if m.startswith('ldr') and len(ops) == 2 and ops[1].type == ARM_OP_MEM and ops[1].mem.base == ARM_REG_PC:
                ea = ((ins.address + 4) & ~3) + ops[1].mem.disp
                v = struct.unpack('<I', img[ea:ea + 4])[0]
                regs[ops[0].reg] = v
                imm.pop(ops[0].reg, None)
                if hit(v):
                    print(f"{ins.address:06x} LIT     {v:#010x}")
                continue
            if m in ('movs', 'mov') and len(ops) == 2:
                if ops[1].type == ARM_OP_IMM:
                    imm[ops[0].reg] = ops[1].imm; regs.pop(ops[0].reg, None)
                elif ops[1].reg in regs:
                    regs[ops[0].reg] = regs[ops[1].reg]; imm.pop(ops[0].reg, None)
                elif ops[1].reg in imm:
                    imm[ops[0].reg] = imm[ops[1].reg]; regs.pop(ops[0].reg, None)
                else:
                    regs.pop(ops[0].reg, None); imm.pop(ops[0].reg, None)
                continue
            if m in ('lsls',) and len(ops) == 3 and ops[2].type == ARM_OP_IMM and ops[1].reg in imm:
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
                w = {'b': 1, 'h': 2}.get(m[3:4], 4) if m[3:4] in ('b', 'h') else 4
                if m.startswith('ldrs'):
                    w = {'b': 1, 'h': 2}[m[4]]
                if hit(ea):
                    kind = 'W' if m.startswith('str') else 'R'
                    v = imm.get(ops[0].reg) if kind == 'W' else None
                    vs = f" value={v:#x}" if v is not None else ''
                    print(f"{ins.address:06x} {kind} {m:<5} {ea:#010x} w{w}{vs}")
                if m.startswith('ldr'):
                    regs.pop(ops[0].reg, None); imm.pop(ops[0].reg, None)
                continue
            if m in ('cmp', 'cmn', 'tst', 'push', 'nop', 'cpsid', 'cpsie', 'dsb', 'isb', 'wfi'):
                continue
            if ops and ops[0].type == ARM_OP_REG:
                regs.pop(ops[0].reg, None); imm.pop(ops[0].reg, None)


if __name__ == '__main__':
    main()
