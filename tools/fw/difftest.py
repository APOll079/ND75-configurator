#!/usr/bin/env python3
"""Differential check: a Python model of a firmware function against the emulated
machine code, over many random and edge inputs (static, offline, no hardware).

A case names one function and gives a model written from the decode. For each
trial RAM, the settings pages and the MMIO registers are filled from a seeded
generator, the case's setup narrows them, then the original code and the model
run from the same state. Compared after every trial:
  - all 16 KB of RAM (the test stack lives outside it),
  - every MMIO write and every call to another firmware function, in order,
    with the call's arguments,
  - the return value, if the case declares one.
Callees are stubbed (the same made-up return value on both sides) unless the
case lists them in `run`; then the model must cover them too.

The per-function figure "code" is the share of the function's instruction bytes
that really ran in passing trials, so an untested branch is visible.

usage: python3 -I difftest.py IMG [--only HEX,...] [--trials N] [--seed N]
                                  [--write difftest_results.tsv] [--uncovered]
"""
import os
import random
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from capstone import CS_ARCH_ARM, CS_MODE_THUMB, Cs  # noqa: E402
from unicorn import (UC_ARCH_ARM, UC_HOOK_BLOCK, UC_HOOK_CODE, UC_HOOK_MEM_READ,  # noqa: E402
                     UC_HOOK_MEM_WRITE, UC_MODE_MCLASS, UC_MODE_THUMB, Uc, UcError)
from unicorn.arm_const import *  # noqa: E402,F403
import coverage  # noqa: E402

RAM, RAMSZ = 0x20000000, 0x4000
STK, STKSZ = 0x20010000, 0x4000
RET = 0x0FFFF000
IOS = [(0x40000000, 0x100000), (0xE000E000, 0x1000), (0x1FFF0000, 0x1000)]
FILL = [(0x40044000, 12), (0x40046000, 12), (0x40048000, 12), (0x4004A000, 12), (0x4001C000, 12), (0x40058000, 12),
        (0x4005E000, 3), (0x40054000, 12), (0x40000000, 42), (0x40002000, 42), (0x40004000, 42), (0x40006000, 42), (0x4000A000, 42),
        (0x40010000, 4), (0x40060000, 14), (0x40062000, 5), (0x4005C000, 40), (0x40026000, 14), (0xE000E100, 1), (0xE000E400, 8), (0xE000E010, 3),
        (0x1FFF0C00, 1)]
PAGES = 0x8000, 0x3000              # flash the application rewrites: random per trial ...
CODE = 0x8C00, 0x9000                # ... except this code in the middle of it
CASES = {}
DIV = {0x140A4, 0x140BC, 0x140D0}   # runtime division: always run, the model uses // and %


class Case:
    def __init__(self, addr, model, args=(), setup=None, run=(), ret=None, trials=60, io=None,
                 stubret=None, outs=None, ins=None, ignore=(), steps=2_000_000):
        self.addr, self.model, self.args, self.setup, self.run = addr, model, args, setup, set(run)
        self.ret, self.trials, self.io, self.stubret = ret, trials, io or {}, stubret or {}
        self.outs, self.ins = outs or {}, ins or {}     # callee: (pointer argument, bytes) it fills / reads
        self.ignore, self.steps = ignore, steps


def dice(*key):
    """the same number on both sides for one trial"""
    return zlib.crc32(repr(key).encode())


def case(addr, **kw):
    """decorator: register a model; `args` is a list of callables rng -> value"""
    def deco(fn):
        CASES.setdefault(addr, []).append(Case(addr, fn, **kw))
        return fn
    return deco


class View:
    def __init__(self, m, size):
        self.m, self.size = m, size

    def __getitem__(self, o):
        return self.m.rd(RAM + o if o < 0x8000 else o, self.size)

    def __setitem__(self, o, v):
        self.m.wr(RAM + o if o < 0x8000 else o, self.size, v)


class Machine:
    """Model side: RAM by offset (m.b/m.h/m.w), any address by rd/wr."""
    def __init__(self, img, ram, pages, io, rng_seed, case_):
        self.img, self.ram, self.pages, self.iomem = img, bytearray(ram), bytearray(pages), dict(io)
        self.b, self.h, self.w = View(self, 1), View(self, 2), View(self, 4)
        self.log, self.seed, self.case, self.ncall, self.seq = [], rng_seed, case_, 0, {}
        self.setting = False        # during setup the settings pages are writable

    def f8(self, a):
        return self.rd(a, 1)

    def rd(self, a, size=1):
        if RAM <= a < RAM + RAMSZ:
            return int.from_bytes(self.ram[a - RAM:a - RAM + size], 'little')
        if 0x8000 <= a < 0xB000:
            return int.from_bytes(self.pages[a - 0x8000:a - 0x8000 + size], 'little')
        if a < 0x40000:
            return int.from_bytes(self.img[a:a + size], 'little')
        if a in self.case.io:
            k = self.seq.get(a, 0)
            self.seq[a] = k + 1
            self.iomem[a] = self.case.io[a](k, self.seed) & 0xFFFFFFFF
        return self.iomem.get(a & ~3, 0) >> (8 * (a & 3)) & ((1 << 8 * size) - 1)

    def wr(self, a, size, v):
        v &= (1 << 8 * size) - 1
        if RAM <= a < RAM + RAMSZ:
            self.ram[a - RAM:a - RAM + size] = v.to_bytes(size, 'little')
        elif self.setting and 0x8000 <= a < 0xB000:
            self.pages[a - 0x8000:a - 0x8000 + size] = v.to_bytes(size, 'little')
        else:
            self.log.append(('w', a, size, v))
            self.iomem[a] = v

    def io(self, a, v=None):
        if v is None:
            return self.rd(a, 4)
        self.wr(a, 4, v)

    def ioset(self, a, bits):
        self.io(a, self.io(a) | bits)

    def ioclr(self, a, bits):
        self.io(a, self.io(a) & ~bits)

    def call(self, a, *args):
        self.log.append(('c', a) + tuple(x if x is None or isinstance(x, bytes) else x & 0xFFFFFFFF for x in args))
        r = stub_value(self.case, a, self.ncall, self.seed, self)
        if a in self.case.outs:
            self.out = out_bytes(self.case, a, self.ncall, self.seed)
        self.ncall += 1
        return r


def stub_value(case_, a, n, seed, mem):
    f = case_.stubret.get(a)
    r = random.Random(f'{seed}/{n}/{a}').getrandbits(32)
    if f is not None:
        r = f(r, mem) if callable(f) else f
    return r & 0xFFFFFFFF


ROM = (0x14390, 0x19F94)                            # tables, fonts, start values


def out_bytes(case_, a, n, seed):
    if len(case_.outs[a]) > 2:                      # (pointer argument, bytes, fn(call number, seed))
        return case_.outs[a][2](n, seed)
    return random.Random(f'{seed}/{n}/{a}/out').randbytes(case_.outs[a][1])


class Emu:
    def __init__(self, img, extents):
        self.img, self.ext, self.md = img, dict(extents), Cs(CS_ARCH_ARM, CS_MODE_THUMB)
        self.insns = {}
        self.reads = None

    def code_of(self, start):
        """instruction addresses -> size, by following branches from the entry"""
        if start in self.insns:
            return self.insns[start]
        end, todo, seen, calls = self.ext[start], [start], {}, set()
        while todo:
            a = todo.pop()
            while start <= a < end and a not in seen:
                i = next(self.md.disasm(self.img[a:a + 4], a, 1), None)
                if i is None:
                    break
                seen[a] = i.size
                mn = i.mnemonic.split('.')[0]
                if mn == 'bl':
                    t = int(i.op_str.lstrip('#'), 16)
                    if t == 0x142CE:            # __ARM_common_switch8: byte table after the call
                        n = self.img[a + 4]
                        todo += [a + 4 + 2 * self.img[a + 5 + k] for k in range(n + 1)]
                        break
                    calls.add(t)
                elif mn == 'b':
                    t = int(i.op_str.lstrip('#'), 16)
                    if start <= t < end:
                        todo.append(t)
                    elif t in self.ext:
                        calls.add(t)            # tail call; a jump into another function's tail just runs
                    break
                elif mn.startswith('b') and mn not in ('bl', 'blx', 'bx', 'bics', 'bkpt'):
                    todo.append(int(i.op_str.lstrip('#'), 16))
                elif mn == 'bx' or (mn == 'pop' and 'pc' in i.op_str):
                    break
                elif mn == 'add' and i.op_str.startswith('pc'):     # halfword jump table right behind
                    n = next((self.img[b] for b in range(a - 2, a - 20, -2) if self.img[b + 1] >> 3 == 5), 0)
                    todo += [a + 4 + 2 * struct.unpack_from('<H', self.img, a + 2 + 2 * k)[0] for k in range(n)]
                    break
                elif mn == 'mov' and i.op_str.startswith('pc'):
                    break
                a += i.size
        self.insns[start] = (seen, calls)
        return self.insns[start]

    def closure(self, c):
        """functions that really run, and the call targets to stub"""
        runs, stubs, todo = set(), set(), [c.addr]
        allowed = c.run | DIV
        while todo:
            f = todo.pop()
            if f in runs:
                continue
            runs.add(f)
            for t in self.code_of(f)[1] if f in self.ext else ():
                if t in allowed:
                    todo.append(t)
                elif t not in runs and t != 0x142CE:
                    stubs.add(t)
        return runs, stubs

    def build(self, c):
        self.runs, self.stubs = self.closure(c)
        u = self.u = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        u.mem_map(0, 0x40000)
        u.mem_write(0, self.img[:0x40000])
        u.mem_map(RAM, RAMSZ)
        u.mem_map(STK, STKSZ)
        u.mem_map(RET & ~0xFFF, 0x1000)
        u.mem_write(RET, b'\x00\xbf\x00\xbf')
        for a, n in IOS:
            u.mem_map(a, n)
            u.hook_add(UC_HOOK_MEM_WRITE, self._iow, begin=a, end=a + n - 1)
        u.hook_add(UC_HOOK_MEM_WRITE, self._iow, begin=0, end=0x3FFFF)
        for a in c.io:
            u.hook_add(UC_HOOK_MEM_READ, self._ior, begin=a, end=a + 3)
        for t in self.stubs:
            u.mem_write(t, b'\x70\x47')
            u.hook_add(UC_HOOK_CODE, self._stub, begin=t, end=t)
        u.hook_add(UC_HOOK_BLOCK, self._block)
        if self.reads is not None:
            u.hook_add(UC_HOOK_MEM_READ, self._read, begin=ROM[0], end=ROM[1] - 1)
        self.case = c

    def _read(self, u, acc, a, size, v, _):
        for k in range(size):
            self.reads.setdefault(a + k, set()).add(self.case.addr)

    def _iow(self, u, acc, a, size, v, _):
        self.log.append(('w', a, size, v & ((1 << 8 * size) - 1)))

    def _ior(self, u, acc, a, size, v, _):
        a &= ~3
        k = self.seq.get(a, 0)
        self.seq[a] = k + 1
        u.mem_write(a, struct.pack('<I', self.case.io[a](k, self.seed) & 0xFFFFFFFF))

    def _stub(self, u, a, size, _):
        if a == self.case.addr or a in self.runs:
            return
        sp = u.reg_read(UC_ARM_REG_SP)
        st = struct.unpack('<8I', u.mem_read(sp, 32))
        args = tuple(u.reg_read(r) for r in (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3)) + st
        if a in self.case.ins:
            k, n = self.case.ins[a]
            args = args[:k] + (bytes(u.mem_read(args[k], n(args) if callable(n) else n)),) + args[k + 1:]
        self.log.append(('c', a) + args)
        if a in self.case.outs:
            u.mem_write(args[self.case.outs[a][0]], out_bytes(self.case, a, self.ncall, self.seed))
        r = stub_value(self.case, a, self.ncall, self.seed, self)
        self.ncall += 1
        u.reg_write(UC_ARM_REG_R0, r)
        # r1-r3 are left alone: the compiler relies on callees it knows not to touch them

    # stub side effects (stubret callables) reach memory through these
    def rd(self, a, size=1):
        return int.from_bytes(self.u.mem_read(a, size), 'little')

    def wr(self, a, size, v):
        self.u.mem_write(a, (v & ((1 << 8 * size) - 1)).to_bytes(size, 'little'))

    def _block(self, u, a, size, _):
        self.blocks[a] = size

    def run(self, ram, pages, io, args, seed):
        u, c = self.u, self.case
        self.log, self.ncall, self.seed, self.seq, self.blocks = [], 0, seed, {}, {}
        u.mem_write(RAM, bytes(ram))
        u.mem_write(PAGES[0], bytes(pages[:CODE[0] - PAGES[0]]))
        u.mem_write(CODE[1], bytes(pages[CODE[1] - PAGES[0]:]))
        for a, n in IOS:
            u.mem_write(a, b'\0' * n) if a != 0x40000000 else None
        for a in self.dirty_io:
            u.mem_write(a, b'\0\0\0\0')
        for a, v in io.items():
            u.mem_write(a, struct.pack('<I', v))
        self.dirty_io = set(io)
        sp = STK + STKSZ - 0x200
        regs = [UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3]
        for k, v in enumerate(args[4:]):
            u.mem_write(sp + 4 * k, struct.pack('<I', v & 0xFFFFFFFF))
        for r, v in zip(regs, list(args[:4]) + [0xBAD0, 0xBAD1, 0xBAD2, 0xBAD3][len(args[:4]):]):
            u.reg_write(r, v & 0xFFFFFFFF)
        self.saved = [0x51510000 + k for k in range(4)]
        for r, v in zip((UC_ARM_REG_R4, UC_ARM_REG_R5, UC_ARM_REG_R6, UC_ARM_REG_R7), self.saved):
            u.reg_write(r, v)
        u.reg_write(UC_ARM_REG_SP, sp)
        u.reg_write(UC_ARM_REG_LR, RET | 1)
        u.emu_start(c.addr | 1, RET, count=c.steps)
        for _ in range(4):                          # WFI stops the emulator: go on behind it
            pc = u.reg_read(UC_ARM_REG_PC) & ~1
            if pc == RET or bytes(u.mem_read(pc - 2, 2)) != b'\x30\xbf':
                break
            u.emu_start(pc | 1, RET, count=c.steps)
        if u.reg_read(UC_ARM_REG_PC) & ~1 != RET:
            raise UcError(0)
        for e in self.log:
            if e[0] == 'w':
                self.dirty_io.add(e[1] & ~3)
        return bytes(u.mem_read(RAM, RAMSZ)), u.reg_read(UC_ARM_REG_R0)


def same_log(a, b):
    if len(a) != len(b):
        return False
    for x, y in zip(a, b):
        if x[0] != y[0] or x[1] != y[1]:
            return False
        if x[0] == 'w' and x != y:
            return False
        if x[0] == 'c' and any(p is not None and p != q for p, q in zip(x[2:], y[2:])):
            return False
    return True


def fmt(e):
    if e is None:
        return '-'
    if e[0] == 'w':
        return f'[{e[1]:#x}]{"" if e[2] == 4 else f".{e[2]}"}={e[3]:#x}'
    return f'{e[1]:#x}(' + ','.join('*' if x is None else x.hex() if isinstance(x, bytes) else f'{x:#x}' for x in e[2:]) + ')'


def run_case(emu, img, c, trials, seed0, verbose=True, stop=False):
    emu.build(c)
    emu.dirty_io = set()
    done, fails = {}, 0
    n = trials or c.trials
    for t in range(n):
        seed = f'{seed0}/{c.addr:x}/{t}'
        rng = random.Random(seed)
        ram = bytearray(rng.randbytes(RAMSZ)) if t % 3 else bytearray(RAMSZ)
        pages = bytearray(rng.randbytes(PAGES[1])) if t % 3 != 1 else bytearray(b'\xff' * PAGES[1])
        pages[CODE[0] - PAGES[0]:CODE[1] - PAGES[0]] = img[CODE[0]:CODE[1]]
        init = Machine(img, ram, pages, {}, seed, c)
        init.t, init.setting = t, True
        if t & 1:                                       # registers: all zero or all random
            init.iomem = {a + 4 * k: rng.getrandbits(32) for a, n in FILL for k in range(n)}
        args = [a(rng) if callable(a) else a for a in c.args]
        if c.setup:
            c.setup(init, rng, *([] if c.setup.__code__.co_argcount < 3 else [args]))   # may edit args in place
        io = dict(init.iomem)
        m = Machine(img, init.ram, init.pages, io, seed, c)
        why = None
        try:
            ram2, r0 = emu.run(init.ram, init.pages, io, args, seed)
        except UcError as e:
            why = f'emulation stopped at {emu.u.reg_read(UC_ARM_REG_PC):#x} ({e})'
        if why is None:
            r = c.model(m, *args)
            rm = bytearray(ram2)
            for lo, hi in c.ignore:
                rm[lo:hi] = m.ram[lo:hi]
            if not same_log(m.log, emu.log):
                k = next((i for i, (p, q) in enumerate(zip(m.log, emu.log)) if not same_log([p], [q])),
                         min(len(m.log), len(emu.log)))
                g = lambda l: fmt(l[k]) if k < len(l) else 'end'  # noqa: E731
                why = f'effect {k}: model {g(m.log)}, code {g(emu.log)}'
            elif rm != m.ram:
                k = [i for i in range(RAMSZ) if rm[i] != m.ram[i]]
                why = 'RAM ' + ', '.join(f'[{i:#x}] model {m.ram[i]:#x} code {rm[i]:#x} was {init.ram[i]:#x}' for i in k[:6]) + f' ({len(k)})'
            elif c.ret:
                mask = (1 << c.ret) - 1
                if (r or 0) & mask != r0 & mask:
                    why = f'return model {(r or 0) & mask:#x} code {r0 & mask:#x}'
        if why:
            fails += 1
            if stop:
                break
            if verbose and fails <= int(os.environ.get('SHOW', 2)):
                print(f'   {c.addr:#x} trial {t} args {[hex(a) for a in args]}: {why}')
        else:
            for a, s in emu.blocks.items():
                done[a] = max(s, done.get(a, 0))
    return n, fails, done


def measure(emu, addr, blocks):
    ins = emu.code_of(addr)[0]
    ran = set()
    for a, s in blocks.items():
        ran.update(range(a, a + s))
    tot = sum(ins.values())
    hit = sum(s for a, s in ins.items() if a in ran)
    return hit, tot, [a for a in sorted(ins) if a not in ran]


def mutate(img, ext, only, n, seed):
    """does the comparison notice a changed instruction? One random bit flipped in n random instructions per function."""
    rng, seen, missed = random.Random(seed), 0, []
    base = Emu(img, ext)
    for addr in sorted(CASES):
        if only and addr not in only:
            continue
        ran = {}
        for c in CASES[addr]:
            ran.update(run_case(base, img, c, 0, '1', False)[2])
        ins, steps = base.code_of(addr)[0], {}
        ran = [a for a in ins if any(b <= a < b + s for b, s in ran.items())]
        for a in rng.sample(ran, min(n, len(ran))):
            bit = rng.randrange(8 * ins[a])
            bad = bytearray(img)
            bad[a + bit // 8] ^= 1 << bit % 8
            emu, hit = Emu(bytes(bad), ext), False
            for c in CASES[addr]:
                keep, c.steps = c.steps, min(c.steps, 300000)
                try:
                    hit = hit or bool(run_case(emu, img, c, 0, '1', False, True)[1])
                except Exception:                   # the changed code cannot even be set up
                    hit = True
                c.steps = keep
            seen += hit
            if not hit:
                missed.append((addr, a, bit))
                print(f'{addr:#07x}: bit {bit} of {a:#x} flipped, not noticed', flush=True)
    print(f'{seen} of {seen + len(missed)} changed instructions noticed')


def main():
    import glob
    import importlib
    img = open(sys.argv[1], 'rb').read()
    opt = lambda k, d=None: sys.argv[sys.argv.index(k) + 1] if k in sys.argv else d  # noqa: E731
    sys.modules.setdefault('difftest', sys.modules['__main__'])
    for p in sorted(glob.glob(os.path.join(HERE, 'models_*.py'))):
        importlib.import_module(os.path.basename(p)[:-3])
    only = {int(x, 16) for x in opt('--only', '').split(',') if x}
    ext = coverage.functions(img)
    size = {s: e - s for s, e in ext}
    for a in CASES:                                 # second entry inside another function: its bytes count there
        if a not in size:
            ext = ext + [(a, min(e for s, e in ext if s < a < e))]
            size[a] = 0
    emu = Emu(img, ext)
    if '--mutate' in sys.argv:
        return mutate(img, ext, only, int(opt('--mutate')), opt('--seed', '1'))
    emu.reads = {} if '--reads' in sys.argv else None
    rows, bad = [], 0
    for addr in sorted(CASES):
        if only and addr not in only:
            continue
        trials = fails = 0
        blocks = {}
        for c in CASES[addr]:
            n, f, b = run_case(emu, img, c, int(opt('--trials', 0)), opt('--seed', '1'))
            trials, fails = trials + n, fails + f
            for a, s in b.items():
                blocks[a] = max(s, blocks.get(a, 0))
        hit, tot, miss = measure(emu, addr, blocks)
        bad += bool(fails)
        rows.append((addr, size[addr], trials, fails, hit, tot))
        print(f"{addr:#07x} {size[addr]:5d} bytes  {trials:4d} trials  {'ok ' if not fails else f'{fails} FAIL'}  code {100 * hit / tot:5.1f}%"
              + (f"  not run: {' '.join(f'{a:x}' for a in miss[:12])}" if miss and '--uncovered' in sys.argv else ''))
    ok = [r for r in rows if not r[3]]
    print(f'{len(ok)} functions match ({sum(r[1] for r in ok)} bytes), {bad} do not')
    if emu.reads:                                   # which table bytes the compared code touched, and from where
        a = ROM[0]
        while a < ROM[1]:
            z, who = a, emu.reads.get(a, set())
            while z < ROM[1] and emu.reads.get(z, set()) == who:
                z += 1
            print(f"{a:#07x}-{z:#07x} {z - a:6d}  {' '.join(f'{x:#x}' for x in sorted(who)[:8]) or 'not read'}{' ..' if len(who) > 8 else ''}")
            a = z
    if '--write' in sys.argv:
        with open(opt('--write'), 'w') as f:
            f.write('# written by difftest.py: addr, bytes, trials, failures, instruction bytes run, instruction bytes\n')
            for r in rows:
                f.write(f'{r[0]:#07x}\t' + '\t'.join(map(str, r[1:])) + '\n')
    sys.exit(bool(bad))


if __name__ == '__main__':
    main()
