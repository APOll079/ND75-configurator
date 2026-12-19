#!/usr/bin/env python3
"""ND75 V1.03 firmware: "live LCD" patch (offline, emulator use only).

Usage: patch.py INPUT.bin OUTPUT.bin [--reassemble]

Never flash the output. It exists to be run in an emulator (tools/fw/emu.py).
Reads the stock image, checks size and 16-bit word sum, writes the patched
image (same size) and prints every changed byte range plus the new word sum.
--reassemble also re-assembles the hook with keystone (pip install
keystone-engine) and checks it against the embedded bytes.
See DESIGN.md for what the patch does and what is unverified.
"""
import sys

SIZE = 0x40000
STOCK_SUM = 0x25FD
HOOK_ADDR = 0x1A000          # free flash (all 0xFF in the stock image)
BL_SITE = 0x3A5A             # stock: bl 0x6ED0 (erase+program ext. flash)
BL_STOCK = bytes.fromhex("03f039fa")
BL_NEW = bytes.fromhex("16f0d1fa")   # bl 0x1A000
TAIL_ADDR = 0x3FFFC          # last 4 bytes must stay untouched

HOOK_ASM = """hook:
  push {r4,r5,r6,r7,lr}
  ldr  r3,[r1]
  ldr  r4,=0x4556494c
  cmp  r3,r4
  bne  stock
  ldr  r5,=0x200000b0
  movs r4,#0
  str  r4,[r5,#0x24]
  movs r4,#1
  str  r4,[r5,#0x20]
  ldrb r0,[r1,#4]
  ldrb r2,[r1,#5]
  ldrb r6,[r1,#6]
  ldrb r7,[r1,#7]
  cmp  r6,#0
  beq  done
  cmp  r7,#0
  beq  done
  ldr  r3,=0x200001aa
  ldrb r3,[r3]
  movs r4,#135
  movs r5,#240
  cmp  r3,#0x30
  bhs  orient
  movs r4,#240
  movs r5,#135
orient:
  adds r3,r0,r6
  cmp  r3,r4
  bhi  done
  adds r3,r2,r7
  cmp  r3,r5
  bhi  done
  movs r5,r6
  muls r5,r7,r5
  lsls r5,r5,#1
  ldr  r3,=4088
  cmp  r5,r3
  bhi  done
  adds r4,r1,#7
  adds r4,r4,#1
  adds r3,r2,r7
  subs r3,r3,#1
  mov  r1,r2
  adds r2,r0,r6
  subs r2,r2,#1
  bl   0x7ab8
  ldr  r7,=0x40046000
  ldr  r0,[r7,#0x28]
  movs r1,#1
  lsls r1,r1,#8
  orrs r0,r1
  str  r0,[r7,#0x28]
  movs r6,#0
  b    check
loop:
  ldrb r0,[r4,r6]
  bl   0x7800
  adds r6,r6,#1
  lsls r0,r6,#24
  bne  check
  ldr  r0,=0x5afa55aa
  ldr  r1,=0x40010000
  str  r0,[r1,#0xc]
check:
  cmp  r6,r5
  blo  loop
  ldr  r0,[r7,#0x24]
  movs r1,#1
  lsls r1,r1,#8
  orrs r0,r1
  str  r0,[r7,#0x24]
done:
  pop  {r4,r5,r6,r7,pc}
stock:
  bl   0x6ed0
  pop  {r4,r5,r6,r7,pc}
.ltorg"""

HOOK_HEX = (
    "f0b50b68244ca34242d1244d00246c6201242c6208794a798e79cf79002e36d0"
    "002f34d01e4b1b788724f025302b01d2f02487258319a34229d8d319ab4226d8"
    "35007d436d00174b9d4220d8cc1d641cd3195b1e11468219521eedf72dfd124f"
    "b86a012109020843b862002608e0a05dedf7c6fb761c300602d10c480c49c860"
    "ae42f4d3786a0121090208437862f0bdecf71efff0bd00bf4c495645b0000020"
    "aa010020f80f000000600440aa55fa5a00000140"
)
HOOK = bytes.fromhex(HOOK_HEX)

# Second hook: replaces the "bl 0x10730" at the end of a 0x72 upload (reload and
# redisplay the stored animation). Skipped when the last chunk was a LIVE chunk.
END_ADDR = 0x1A100
END_SITE = 0x3B0C
END_STOCK = bytes.fromhex("0cf010fe")   # bl 0x10730
END_NEW = bytes.fromhex("16f0f8fa")     # bl 0x1A100
END_ASM = """endhook:
  push {r4,lr}
  ldr  r0,=0x20000298
  ldr  r0,[r0]
  ldr  r1,=0x4556494c
  cmp  r0,r1
  beq  out
  bl   0x10730
out:
  pop  {r4,pc}
.ltorg"""
END_HEX = (
    "10b5044800680449884201d0f6f710fb10bd00bf980200204c495645"
)
END = bytes.fromhex(END_HEX)


def wsum(b):
    return sum(int.from_bytes(b[i:i + 2], "little") for i in range(0, len(b), 2)) & 0xFFFF


def ranges(a, b):
    out, i = [], 0
    while i < len(a):
        if a[i] != b[i]:
            j = i
            while j < len(a) and a[j] != b[j]:
                j += 1
            out.append((i, j))
            i = j
        else:
            i += 1
    return out


def reassemble():
    from keystone import Ks, KS_ARCH_ARM, KS_MODE_THUMB
    ks = Ks(KS_ARCH_ARM, KS_MODE_THUMB)
    enc, _ = ks.asm(HOOK_ASM, HOOK_ADDR)
    bl, _ = ks.asm("bl 0x%x" % HOOK_ADDR, BL_SITE)
    assert bytes(enc) == HOOK, "hook bytes differ from the assembly source"
    enc2, _ = ks.asm(END_ASM, END_ADDR)
    assert bytes(enc2) == END, "end hook bytes differ from the assembly source"
    bl2, _ = ks.asm("bl 0x%x" % END_ADDR, END_SITE)
    assert bytes(bl2) == END_NEW, "end bl encoding differs"
    assert bytes(bl) == BL_NEW, "bl encoding differs"
    print("reassemble: embedded bytes match the assembly source")


def main(argv):
    args = [a for a in argv[1:] if not a.startswith("--")]
    if len(args) != 2:
        print(__doc__)
        return 2
    src, dst = args
    img = bytearray(open(src, "rb").read())
    if len(img) != SIZE:
        print("refuse: input is %d bytes, expected %d" % (len(img), SIZE))
        return 1
    s = wsum(img)
    if s != STOCK_SUM:
        print("refuse: word sum 0x%04X, expected 0x%04X (not stock V1.03)" % (s, STOCK_SUM))
        return 1
    if bytes(img[BL_SITE:BL_SITE + 4]) != BL_STOCK or bytes(img[END_SITE:END_SITE + 4]) != END_STOCK:
        print("refuse: unexpected bytes at the call sites")
        return 1
    end = HOOK_ADDR + len(HOOK)
    if end > END_ADDR or set(img[HOOK_ADDR:END_ADDR + len(END)]) != {0xFF}:
        print("refuse: hook area 0x%X..0x%X is not free" % (HOOK_ADDR, END_ADDR + len(END)))
        return 1
    if "--reassemble" in argv:
        reassemble()
    orig = bytes(img)
    img[HOOK_ADDR:end] = HOOK
    img[BL_SITE:BL_SITE + 4] = BL_NEW
    img[END_ADDR:END_ADDR + len(END)] = END
    img[END_SITE:END_SITE + 4] = END_NEW
    assert len(img) == SIZE and img[TAIL_ADDR:] == orig[TAIL_ADDR:]
    open(dst, "wb").write(img)
    print("input  word sum 0x%04X" % s)
    print("changed ranges (%d bytes total):" % sum(b - a for a, b in ranges(orig, img)))
    for a, b in ranges(orig, img):
        print("  0x%05X..0x%05X (%d B)  %s -> %s" % (a, b - 1, b - a,
              orig[a:min(b, a + 8)].hex() + ("..." if b - a > 8 else ""),
              bytes(img[a:min(b, a + 8)]).hex() + ("..." if b - a > 8 else "")))
    print("output size %d, word sum 0x%04X" % (len(img), wsum(img)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
