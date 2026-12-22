"""Models of the main loop parts (0x194-0x778), the flash controller, the clock set-up,
the image unpacker and the small runtime routines. See difftest.py.
"""
import struct

from difftest import case, dice
from models_panel import U8
from models_keys import pick, report_key
from models_usb import SCB, U, W

SEND = 0xA90


def sleep_common(m, bt):
    call = m.call
    m.io(0xE000E010, 0)
    for f, *a in ((0x98C, 0x13), (0x13764,), (0x13782,), (0x60C0,), (0x386C,), (0x39B0,)):
        call(f, *a)
    m.io(0x40010000, m.io(0x40010000) & 0xFFFFFFFE | 0x5AFA0000)
    call(0xB45C), call(0x6BF4), call(0x7C66)


def vendor(m, code, arg):                           # report 5: a6 code arg, over the radio frame ab
    m.b[0x5D], m.b[0x81], m.b[0x82], m.b[0x83] = 1, 0xA6, code, arg


def radio_setup(m, r):
    for a, v in ((5, (1, 1, 1, 0)), (0xEF, (0, 1, 2)), (0xE0, (0, 0, 1)), (0xEE, (0, 1, 2)), (0x99, (0, 0, 1)), (0x9B, (0, 0, 4)), (0xDE, (1, 2)), (0xEB, (0, 1)), (0x10E, (0, 0, 0, 1))):
        pick(m, r, a, *v)
    m.w[0x100] = r.choice([0, 1, 3, 6, 600])


@case(0x194, setup=radio_setup, trials=600)
def radio_main(m):
    """every 100 ms without the cable: sleep counter, goodbye messages, deep sleep"""
    b = m.b
    if b[5] == 0:
        return
    b[5] = 0
    if b[0xEF]:
        b[0xEF] -= 1
        if b[0xEF] == 0:
            vendor(m, 0xFF, 1)
    if m.w[0x100] == 0:
        return
    if b[0xE0] == 0 and b[0xEE] and b[0x99] == b[0x9B] == 0:
        m.w[0x100] -= 1
        if m.w[0x100] == 5 and b[0xDE] == 1:
            b[0xE9], b[0xFD] = 1, 0x55
        if m.w[0x100] == 2 and b[0xDE] == 2 and b[0xEB]:
            vendor(m, 0xFE, 2)
    if m.w[0x100] and b[0x10E] == 0:
        return
    sleep_common(m, True)
    m.call(0xDBA)
    m.io(U + 0x10, m.io(U + 0x10) & 0xB7FFFFFF)
    m.call(0x7F78, 10), m.call(0x1096)
    m.io(0x40060010, (m.io(0x40060010) & ~7) + 2)
    m.io(SCB, 2), m.io(SCB, 0)
    for f in (0xEEC, 0x8E54, 0x1368E, 0x393C, 0x6F58, 0x7C90, 0x4380):
        m.call(f)
    m.h[0x10A] = 0x118                              # 280 of 300: battery is read 2 s after waking
    if b[0xDE] == 2 and b[0xEB]:
        vendor(m, 0xFF, 1)


FLAGS = (0x58, 0x5C, 0x5A, 0x5B, 0x59, 0x5D, 0x31)


def usb_setup(m, r):
    pick(m, r, 5, 0, 1), pick(m, r, 0xAC, 0, 0, 1)
    m.h[0x108] = r.choice([0, 1, 5])
    m.w[0x12E8] = r.getrandbits(32) & ~2 | r.choice([0, 2])
    for a in FLAGS:
        pick(m, r, a, 0, 1, 1, 2)


@case(0x2E4, setup=usb_setup, stubret={SEND: lambda r, m: 0 if r % 3 else 1 + r % 5}, trials=600)
def usb_main(m):
    b = m.b
    if b[5]:
        b[5] = 0
        if m.h[0x108]:
            m.h[0x108] -= 1
    if (m.w[0x12E8] & 2 or b[0xAC]) and m.h[0x108] == 0:
        m.call(0x7FA4, 100)
        sleep_common(m, False)
        for f in (0x10C2, 0x8E54, 0x1368E, 0x393C, 0x6F58, 0x7C90):
            m.call(f)
    m.call(0x42CE)

    def send(flag, ep, a, n):
        if m.call(SEND, ep, 0x20000000 + a, n) == 0:
            b[flag] = 0
            return True
    if b[0x58] == 1:
        send(0x58, 1, 0x99, 8)
    if b[0x5C] == 1:
        send(0x5C, 2, 0x1380, 16)
    if b[0x5A] == 1:
        send(0x5A, 2, 0x74, 3)
    elif b[0x5B] == 1:
        send(0x5B, 2, 0x70, 2)
    elif b[0x59] == 1:
        if send(0x59, 2, 0x8C, 5):
            b[0x8E] = b[0x8F] = b[0x90] = 0         # mouse movement and wheel are one-shot
    elif b[0x5D]:
        b[0x80] = 5
        send(0x5D, 2, 0x80, 4)
    if b[0x31]:
        send(0x31, 4, 0x1298, 64)


def timers_setup(m, r):
    b = m.b
    for a, v in ((4, (0, 1)), (3, (0, 1)), (2, (1, 1, 1, 0)), (0xF2, (0, 1, 2)), (0xF3, (0, 1, 6)), (0x1D9, (0, 1, 14)), (0x6C, (0, 255, 246, 6, 1, 100)),
                 (0xDE, (0, 1, 2)), (6, (0, 49, 49, 49)), (0x99, (0, 0, 1)), (0x9B, (0, 0, 4)), (0xB4, (0, 1, 2)),
                 (0x46, (0xD2, 0xEF, 0xEA, 0xEB, 0xEC, 0xF6, 0xDF, 4)), (0x40, (0, 1)), (0xF5, (0, 1, 2)), (7, (0, 3, 4, 200, 255)), (0xBA, (0, 0, 1, 2)), (0xB0, (0, 1, 2, 3)), (8, (0, 8, 9))):
        pick(m, r, a, *v)
    m.w[0x10C] = r.choice([0, 1, 2])
    m.h[0x10A] = r.choice([0, 298, 299, 300])
    m.h[0x6E] = r.choice([0, 1, 1, 30])


@case(0x42A, run=[0x2176], setup=timers_setup, stubret={}, trials=4000)
def timers(m):
    b, h, call = m.b, m.h, m.call
    if b[4]:                                        # 0.5 ms
        b[4] = 0
        call(0x2090)
    if b[3]:                                        # 1 ms
        b[3] = 0
        for f in (0x13A84, 0x4316, 0x2092, 0x6560):
            call(f)
        if b[0xF2] and b[0xF3]:                     # no answer from the module: twice, 6 ms apart
            b[0xF3] -= 1
            if b[0xF3] == 0:
                b[0xF3], b[0xE5] = 6, 1
                b[0xF2] -= 1
    if not b[2]:
        return
    b[2] = 0                                        # 2 ms
    if b[0x1D9] == 14:
        call(0x61E4)                                # picture upload: the LED timer is off, scan here
    v = b[0x6C]
    if v:                                           # code 0x9A: Win down, Space down 18 ms later, up after 480 ms, Win up
        b[0x6C] -= 1
        if v in (255, 246, 6, 1):
            b[0x49], b[0x46] = int(v > 100), 0x2C if v in (246, 6) else 0xE3
            report_key(m)
    if h[0x10C]:
        h[0x10C] -= 1
        if h[0x10C] == 0:                           # after start: tell the module the mode
            if b[0xDE] in (1, 2):
                call(0x4A9E if b[0xDE] == 1 else 0x4A90)
                b[0x12EC] = 0
                call(0xD0A)
            else:
                call(0x4A82)
    if b[0xDE] == 2:
        call(0x5532), call(0x550E)                  # counters of the unused nRF24 driver
    call(0x12044)
    b[6] += 1
    if b[6] > 49:                                   # 100 ms
        b[6], b[5] = 0, 1
        slow(m)
    call(0x2016), call(0x2018)


def slow(m):
    b, h, call = m.b, m.h, m.call
    if b[0x1D9]:
        call(0x10764, 14)
    if b[0x99] == 0 and b[0x9B] == 0:
        h[0x10A] += 1
        if h[0x10A] > 299:                          # battery every 30 s, not while keys are held
            h[0x10A], b[0xEA] = 0, 1
            call(0x135EE), call(0x4A38, None)
    if b[0xB4]:
        b[0xB4] -= 1
        if b[0xB4] == 0:
            b[0xB2] = 0                             # live window closed
    if h[0x6E]:
        h[0x6E] -= 1
        if h[0x6E] == 0:
            held(m, b[0x46])
    b[7] += 1                                       # never reset: skips the clock for 4 of 256 passes
    if b[7] > 4:
        if b[0xBA]:
            b[0xBA] -= 1
        elif b[0xB0] not in (1, 2):
            call(0x7CDC)
    b[8] += 1
    if b[8] > 9:
        b[0xEE], b[8] = m.f8(0x9006), 0             # sleep setting comes back from flash


def held(m, c):
    """3 s after a mode key went down, if [0x46] still holds it, so no other key event came in between"""
    b, call = m.b, m.call
    if c == 0xD2:
        b[0xE0] = b[0x17C] = b[0x163] = 0
        call(0xDE12)
    elif c == 0xEF:
        call(0xE04A, 7)
        b[0x40] = 1 if b[0x40] == 0 else 0
        b[0xAD], b[0x4C] = 0, b[0x40]
        if b[0x1D9] == 1:
            call(0xF092, 7), call(0xF092, 6)
        call(0xDEEE)
    elif c in (0xEA, 0xEB, 0xEC, 0xF6):
        if b[0xDE] == (2 if c == 0xF6 else 1) and b[0xF5]:
            b[0xF5] -= 1
            m.h[0x6E], b[0xFD], b[0xE9] = 5, 0x51, 1
    elif c == 0xDF:
        b[0x1D9], b[0x1D8] = 13, 0
        call(0x1078A, 0x2EE)


@case(0x6FE4)
def seed_random(m): m.call(0x6FB8, 1)


@case(0x120, args=[W, W], run=[0x6FE4], ret=32)
def runtime_init(m, a, b):
    m.call(0x6FB8, 1)
    return a


@case(0x128)
def runtime_exit(m): pass


def ring_setup(m, r):
    m.w[0x272C] = 0x20002650 + 4 * r.choice([0, 5, 54, 53])
    m.w[0x2730] = 0x20002650 + 4 * r.choice([0, 5, 54, 53])


@case(0x15C, setup=ring_setup, ret=32, trials=200)
def rand(m):
    """library rand(): additive generator over 55 words, 31 bits out"""
    p, q = m.w[0x272C], m.w[0x2730]
    v = m.w[q] + m.w[p] & 0xFFFFFFFF
    m.w[q] = v
    p, q = p + 4, q + 4
    if p >= 0x2000272C:
        p = 0x20002650
    elif q >= 0x2000272C:
        q = 0x20002650
    m.w[0x272C], m.w[0x2730] = p, q
    return v & 0x7FFFFFFF


# ------------------------------------------------------------ flash controller
FC = 0x40062000
BUSY2 = lambda k, s: (1 if k < dice(s) % 3 else 0) | (4 if dice(s, 'e') % 6 == 0 else 0)  # noqa: E731


def wait(m):
    while m.io(FC + 4) & 1:
        pass


@case(0x137E0, args=[lambda r: r.choice([0x8000, 0x9400, 0x7C00, 0xAC00])], io={FC + 4: BUSY2})
def flash_erase(m, a):
    if a >= 0x8000:                                 # the code below is protected here
        m.io(0x4001000C, 0x5AFA55AA)
        m.io(FC + 8, 2), m.io(FC + 0x10, a)
        wait(m)
        m.ioset(FC + 8, 0x40)
        wait(m)


def programmer(bytes_):
    def fn(m, a, n, p):
        if a < 0x8000:
            return 1
        left = (n + 3 & ~3) // 4 if bytes_ else n
        m.ioclr(FC + 4, 4)
        m.io(FC + 8, 1), m.io(FC + 0x10, a)
        while left:                                 # two words at a time
            m.io(FC + 0xC, m.rd(p, 4))
            if a & 4 or left == 1:
                m.ioset(FC + 8, 0x40)
                wait(m)
                if m.io(FC + 4) & 4:
                    return 1
            a, p, left = a + 4, p + 4, left - 1
            if not a & 4:
                m.io(FC + 8, 1), m.io(FC + 0x10, a)
        return 0
    return fn


FA = lambda r: r.choice([0x9000, 0x9004, 0x9408, 0x7000])  # noqa: E731
case(0x13814, args=[FA, lambda r: r.choice([0, 1, 4, 64, 0x400]), 0x20001000], ret=32, io={FC + 4: BUSY2}, trials=200)(programmer(True))
case(0x138FA, args=[FA, lambda r: r.choice([0, 1, 2, 16, 0x100]), 0x20001000], ret=32, io={FC + 4: BUSY2}, trials=200)(programmer(False))


@case(0x138A4, args=[FA, lambda r: r.choice([0, 1, 16]), 0x20001000], ret=32, io={FC + 4: BUSY2}, trials=200)
def flash_burst(m, a, n, p):
    if a < 0x8000:
        return 1
    m.ioclr(FC + 4, 4)
    m.io(FC + 8, 1), m.io(FC + 0x10, a)
    wait(m)
    for k in range(n):
        m.io(FC + 0xC, m.rd(p + 4 * k, 4))
    m.ioset(FC + 8, 0x40)
    wait(m)
    return m.io(FC + 4) >> 2 & 1


# ------------------------------------------------------------ clocks
SYS = 0x40060000


@case(0x14052, io={SYS + 8: lambda k, s: 0x40 if k > dice(s) % 3 else 0, SYS + 0xC: lambda k, s: 0x40 if k > dice(s, 1) % 3 else 0x10})
def clock_48mhz(m):
    m.io(FC, 0x5AFA0039)
    m.io(SYS + 4, 0x8002)
    while not m.io(SYS + 8) & 0x40:
        pass
    m.io(SYS + 0xC, 4)
    while m.io(SYS + 0xC) >> 4 & 7 != 4:
        pass
    m.io(SYS + 0x10, 0)
    m.ioclr(SYS + 0x10, 8)


@case(0x13FA8, ret=None, io={SYS + 0xC: lambda k, s: (dice(s) % 5) << 4, SYS + 0x10: lambda k, s: dice(s, 'd') % 16}, trials=300)
def clock_measure(m):
    v = (12000000, 32000, 16000000, 32768, 48000000)[m.io(SYS + 0xC) >> 4 & 7]
    v >>= m.io(SYS + 0x10) & 7
    if m.io(SYS + 0x10) & 8:
        v = v * 2 // 3
    m.w[0x260] = v
    m.io(FC, 0x5AFA0039 if v > 48000000 else 0x5AFA0029 if v > 23999999 else 0x5AFA0000)


@case(0x13F6C, ret=32)
def heap_limits(m): return 0x20002798


def profile(n, seed):
    v = dice(seed, n, 'p') & 255
    return bytes([(0 if v > 40 else v, 0x80 | v if v > 40 else v)[n] if n < 2 else v])


def profile_setup(m, r):
    for k in range(0x50):
        m.b[0x208 + k] = profile(k + 2, m.seed)[0]
    if r.random() < .5:
        m.b[0x208 + r.randrange(0x50)] ^= 1


@case(0x13480, stubret={0x8C00: lambda r, m: r % 60 == 0, 0x133CE: lambda r, m: r % 3}, outs={0x8C00: (1, 1, profile)}, ret=8, trials=600,
      setup=profile_setup)
def gauge_check(m):
    """gauge asleep, not ready, or with another battery profile: set it up again"""
    if m.call(0x8C00, 8, None):
        return 1
    a = m.out[0]
    if m.call(0x8C00, 11, None):
        return 1
    if a == 0 and m.out[0] & 0x80:
        for k in range(0x50):
            if m.call(0x8C00, 0x10 + k, None):
                return 1
            if m.out[0] != m.b[0x208 + k]:
                break
        else:
            return 0
    return m.call(0x133CE)


# ------------------------------------------------------------ library routines
DIV = lambda r: r.choice([r.getrandbits(32), r.randrange(300), 1 << r.randrange(32)])  # noqa: E731


@case(0x140A4, args=[DIV, DIV], ret=32, trials=4000)
def divide(m, a, b): return a // b if b else 0


@case(0x10272, args=[DIV, DIV], ret=32, trials=2000)
def digit(m, a, b): return a // b % 10 if b else 0


FL = lambda r: r.choice([r.getrandbits(32), struct.unpack('<I', struct.pack('<f', r.uniform(-1e4, 1e4)))[0], r.choice([0, 0x80000000, 0x3F800000, 0x42C80000, 0x7F800000, 1])])  # noqa: E731


def f32(v): return struct.unpack('<f', struct.pack('<I', v))[0]


@case(0x142E8, args=[FL, FL], ret=32, trials=6000)
def float_multiply(m, a, b):
    """single precision, round to even, no denormals"""
    ea, eb, s = a >> 23 & 255, b >> 23 & 255, (a ^ b) & 0x80000000
    if ea == 255 or eb == 255:
        nan = lambda v, e: e == 255 and v & 0x7FFFFF      # noqa: E731
        if nan(a, ea) or nan(b, eb) or ea == 0 or eb == 0:
            return 0x7FC00000
        return s | 0x7F800000
    if ea == 0 or eb == 0:
        return s
    x = abs(f32(a) * f32(b))
    if x < 2.0 ** -126 * (1 - 2.0 ** -25):
        return s
    try:
        v = struct.unpack('<I', struct.pack('<f', x))[0]
    except OverflowError:
        return s | 0x7F800000
    return s | v


@case(0x141FE, args=[FL], ret=32, trials=3000)
def float_to_uint(m, a):
    e = a >> 23 & 255
    if a >> 31:
        return 0
    if e == 255:
        return 0 if a & 0x7FFFFF else 0xFFFFFFFF
    return min(int(f32(a)), 0xFFFFFFFF)


@case(0x130E4, args=[U8, U8, lambda r: struct.unpack('<I', struct.pack('<f', r.uniform(0, 500)))[0], lambda r: r.choice([3, 4, 5]), W, W, lambda r: r.choice([16, 24, 32])], run=[0x142E8, 0x141FE, 0x1304A], trials=200)
def draw_float(m, x, y, v, n, fg, bg, size):
    """no caller: a number with two decimals"""
    v = int(struct.unpack('<f', struct.pack('<f', f32(v) * 100.0))[0])
    k = 0
    while k < n:
        d = v // 10 ** (n - k - 1) % 10
        if k == n - 2:
            m.call(0x12D8C, x + size // 2 * (n - 2), y, 0x2E, fg, bg, size, 0)
            k, n = k + 1, n + 1
        m.call(0x12D8C, x + size // 2 * k, y, d + 48, fg, bg, size, 0)
        k += 1


@case(0x14278, args=[0x19F14, 0x20000000, 0x264], steps=20000)
def unpack(m, src, dst, n):
    """start values of RAM 0..0x263: runs of literals, zeros and copies"""
    end = dst + n
    while dst < end:
        c = m.f8(src)
        src += 1
        lit, k = c & 7, c >> 4
        if lit == 0:
            lit, src = m.f8(src), src + 1
        if k == 0:
            k, src = m.f8(src), src + 1
        for _ in range(lit - 1):
            m.wr(dst, 1, m.f8(src))
            src, dst = src + 1, dst + 1
        if c & 8:
            back, src = dst - m.f8(src), src + 1
            for _ in range(k + 2):
                m.wr(dst, 1, m.f8(back))
                back, dst = back + 1, dst + 1
        else:
            for _ in range(k):
                m.wr(dst, 1, 0)
                dst += 1
