#!/usr/bin/env python3
"""List the constant bytes the Windows driver writes into each HID frame.

Static only: reads DeviceDriver.exe (ND75 ISO Driver 1.0.0.0, the Inno call
filter already undone) and never runs it. For every call to one of the send
wrappers below, finds the buffer that is pushed as the first argument
(`lea eax, [ebp - X]; push eax`), walks back to the start of the function and
prints every immediate stored into that buffer, as wire offsets (offset 0 is
the HID report id). Values computed at run time are not shown.

usage: python3 -I drv_frames.py DeviceDriver.exe [WRAPPER_VA ...]

Default wrappers (ND75 build; see docs/CROSSCHECK_AK980.md section 2):
  0x44edb0  65-byte SetFeature (USB), report id added by the wrapper: the
            caller's byte 0 lands at wire offset 1
  0x44efa0  USB command + GetFeature, same framing
  0x44f4d0  33-byte output report (2.4G dongle), caller's buffer starts with
            the report id
Needs capstone.
"""
import struct
import sys

from capstone import CS_ARCH_X86, CS_MODE_32, Cs
from capstone.x86 import X86_OP_IMM, X86_OP_MEM, X86_REG_EBP

# wrapper VA -> shift from caller buffer offset to wire offset
WRAPPERS = {0x44EDB0: 1, 0x44EFA0: 1, 0x44F4D0: 0}


def load(path):
    d = open(path, 'rb').read()
    pe = struct.unpack_from('<I', d, 0x3C)[0]
    nsec = struct.unpack_from('<H', d, pe + 6)[0]
    opt = struct.unpack_from('<H', d, pe + 20)[0]
    base = struct.unpack_from('<I', d, pe + 24 + 28)[0]
    for i in range(nsec):
        o = pe + 24 + opt + 40 * i
        name = d[o:o + 8].rstrip(b'\0')
        vs, va, rs, ro = struct.unpack_from('<IIII', d, o + 8)
        if name == b'.text':
            return d[ro:ro + rs], base + va
    raise SystemExit('no .text')


def main():
    code, text_va = load(sys.argv[1])
    wr = {int(a, 16): (1 if int(a, 16) != 0x44F4D0 else 0) for a in sys.argv[2:]} or WRAPPERS
    md = Cs(CS_ARCH_X86, CS_MODE_32)
    md.detail = True
    md.skipdata = True
    ins = list(md.disasm(code, text_va))
    # function starts: first instruction after a run of int3 padding
    starts = set()
    for k in range(1, len(ins)):
        if ins[k - 1].mnemonic == 'int3' and ins[k].mnemonic != 'int3':
            starts.add(ins[k].address)
    for k, c in enumerate(ins):
        if c.mnemonic != 'call' or not c.operands or c.operands[0].type != X86_OP_IMM:
            continue
        tgt = c.operands[0].imm
        if tgt not in wr:
            continue
        # buffer: last `lea reg, [ebp - X]` before the call
        buf = None
        for j in range(k - 1, max(k - 12, 0), -1):
            p = ins[j]
            if p.mnemonic == 'lea' and p.operands[1].type == X86_OP_MEM and p.operands[1].mem.base == X86_REG_EBP:
                buf = p.operands[1].mem.disp
                break
        j = k
        while j > 0 and ins[j].address not in starts:
            j -= 1
        fstart = ins[j].address
        stores = {}
        for p in ins[j:k]:
            if p.mnemonic != 'mov' or len(p.operands) != 2:
                continue
            dst, src = p.operands
            if dst.type != X86_OP_MEM or dst.mem.base != X86_REG_EBP or src.type != X86_OP_IMM or buf is None:
                continue
            off = dst.mem.disp - buf
            if not 0 <= off < 0x41:
                continue
            v = src.imm & ((1 << (8 * dst.size)) - 1)
            for b in range(dst.size):
                stores[off + b + wr[tgt]] = (v >> (8 * b)) & 0xFF
        s = ' '.join(f'{o}:{v:02x}' for o, v in sorted(stores.items()))
        print(f'{c.address:08x} fn {fstart:08x} -> {tgt:08x}  buf ebp{buf:+#x}  {s}' if buf is not None
              else f'{c.address:08x} fn {fstart:08x} -> {tgt:08x}  buf ?')


if __name__ == '__main__':
    main()
