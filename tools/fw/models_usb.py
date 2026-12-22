"""Models of the USB device stack (0xA58-0x1D9C), the timer chain, sleep, the factory
reset pages and small start-up functions. See difftest.py.

Endpoint 0 answers by loading the packet memory (0x125C) and arming the control
register 0x4005C018 + 4*ep: 0x80000000 NAK, 0xA0000000 + n ACK with n bytes, 0xE0000000 stall, 0 off.
0x18A6 and 0x194C (end of a control transfer) have no model: they hold the bootloader branch.
"""
from difftest import case, dice
from models_panel import P0, P1, P2, P3
from models_keys import pick

U = 0x4005C000
CTL = U + 0x18
SR, IC = U + 4, U + 8
F, HALT, IDLE = 0x12E8, 0x10, 0x20                  # flags; [0x10+ep] halted; [0x20+interface]
ACK, STALL, PMW, PMR = 0x119E, 0xECA, 0x125C, 0x1240
EP = lambda r: r.randrange(9)                       # noqa: E731
W = lambda r: r.getrandbits(32)                     # noqa: E731


@case(0xA58)
def pwm_clock(m):
    B = 0x40042000
    for o, v in ((8, 0xF00), (0x10, 0xF5BF), (0xC, 0), (0x14, 0), (0, 0x3302), (4, 0x700), (0x18, 1), (0x1C, 0), (0x20, 0), (0x24, 0xAA)):
        m.io(B + o, v)


# ------------------------------------------------------------ endpoint helpers
@case(0x117A, args=[EP])
def ep_off(m, n):
    if n < 7:
        m.io(CTL + 4 * n, 0)


@case(0x118C, args=[EP])
def ep_nak(m, n):
    if n < 7:
        m.io(CTL + 4 * n, 0x80000000)


@case(0x119E, args=[EP, lambda r: r.randrange(0x41)])
def ep_ack(m, n, k):
    if n < 7:
        m.io(CTL + 4 * n, 0xA0000000 + k)


@case(0xECA, args=[EP], io={SR: lambda k, s: dice(s, k)}, trials=100)
def ep_stall(m, n):
    if n < 7 and (n or not m.io(SR) & 1 << 24):
        m.io(CTL + 4 * n, 0xE0000000)


@case(0x116C, args=[lambda r: r.randrange(32)])
def ep_toggle_clear(m, n): m.ioclr(U + 0x3C, 1 << n)


@case(0xC4C, args=[EP, W])
def ep_buffer(m, n, v):
    if 1 <= n <= 6:
        m.io(U + 0x44 + 4 * n, v)


WAIT = lambda bits: (lambda k, s: bits if k < dice(s) % 3 else 0)  # noqa: E731


def pm_write(base):
    def fn(m, a, v):
        m.io(U + base, a), m.io(U + base + 4, v), m.io(U + base + 8, 1)
        while m.io(U + base + 8) & 1:
            pass
    return fn


def pm_read(base, dst):
    def fn(m, a):
        m.io(U + base, a), m.io(U + base + 8, 2)
        while m.io(U + base + 8) & 2:
            pass
        m.w[dst] = m.io(U + base + 4)
    return fn


case(0x125C, args=[W, W], io={U + 0x80: WAIT(1)})(pm_write(0x78))
case(0x1240, args=[W], io={U + 0x80: WAIT(2)})(pm_read(0x78, 0x34))
case(0x11F6, args=[W, W], io={U + 0x8C: WAIT(1)})(pm_write(0x84))
case(0x11B4, args=[W], io={U + 0x8C: WAIT(2)})(pm_read(0x84, 0x38))
EPN = lambda r: r.randrange(1, 7)                   # noqa: E731


@case(0x11CC, args=[EPN, lambda r: r.randrange(0x44)], ret=8)
def ep_get_byte(m, n, i):
    if i >= 0x40:
        return 0
    m.call(0x11B4, m.w[0x264 + 4 * (n - 1)] + (i >> 2))
    return m.w[0x38] >> 8 * (i & 3)


@case(0x120A, args=[EPN, lambda r: r.randrange(0x44), lambda r: r.randrange(256)])
def ep_put_byte(m, n, i, v):
    if i < 0x40:
        a = m.w[0x264 + 4 * (n - 1)] + (i >> 2)
        m.call(0x11B4, a)
        s = 8 * (i & 3)
        m.call(0x11F6, a, v << s | m.w[0x38] & ~(0xFF << s))


def send_setup(m, r, a):
    n = a[0]
    m.b[HALT + n] = r.choice([0, 0, 0, 1])
    m.w[0x27C + 4 * n] = r.choice([0x40, 0x40, 8])


@case(0xA90, args=[lambda r: r.randrange(8), 0x20001300, lambda r: r.choice([0, 1, 8, 9, 16, 21, 63, 64, 65])], setup=send_setup, ret=8, trials=500,
      io={CTL + 4 * k: (lambda q: lambda k, s: (4, 4, 4, 5, 0, 7)[dice(s, q) % 6] << 29)(k) for k in range(8)})
def ep_send(m, n, p, ln):
    """0 sent, 1 busy, 2 endpoint off, 3 halted, 4 bad argument, 5 longer than the endpoint"""
    c = m.io(CTL + 4 * n)
    if not c >> 31:
        return 2
    if n == 0 or n > 6 or ln > 0x40:
        return 4
    if m.io(CTL + 4 * n) >> 29 != 4:
        return 1
    if m.b[HALT + n]:
        m.call(STALL, n)
        return 3
    if m.w[0x27C + 4 * n] < ln:
        return 5
    a = m.w[0x264 + 4 * (n - 1)]
    for k in range(0, ln, 4):
        m.call(0x11F6, a + k, m.rd(p + k, 4))
    m.call(ACK, n, ln)
    return 0


@case(0xB2C, setup=lambda m, r: m.b.__setitem__(0x32, r.choice([0, 5, 0x3F])), io={U + 0x24: lambda k, s: (4, 4, 5)[dice(s) % 3] << 29 | (0x40, 0x40, 8, 63)[dice(s, 1) % 4]}, trials=200)
def bulk_out(m):
    """picture data: 64 packets fill the 4 KB buffer at 0x298"""
    if m.io(U + 0x24) >> 29 == 4:
        for k in range((m.io(U + 0x24) & 0x7F) >> 2):
            m.call(PMR, 4 * k + 0xC0)
            m.w[0x298 + m.b[0x32] * 0x40 + 4 * k] = m.w[0x34]
        m.ioset(IC, 0x400)
        m.b[0x32] += 1
        if m.b[0x32] > 0x3F:
            m.b[0x32], m.b[0x30] = 0, 1
    m.io(U + 0x24, 0xA0000000)


# ------------------------------------------------------------ interrupts
def ic(v, *calls):
    def fn(m):
        m.io(IC, v)
        for c in calls:
            m.call(c)
    return fn


for _a, _v in ((0xE40, 0x20), (0xE4A, 0x10), (0xE54, 8), (0xE5E, 4), (0xE68, 2), (0xE72, 1), (0xE7C, 0x2000), (0xE88, 0x1000), (0xE94, 0x800), (0xEB2, 0x200), (0xEBE, 0x100), (0x1358, 0x4000000)):
    case(_a)(ic(_v))
case(0xEA0)(ic(0x400, 0xB2C))


@case(0xEEC)
def usb_wake(m):
    m.ioset(0x40060000, 1)
    m.call(0x14052), m.call(0x13FA8), m.call(0x1344)


@case(0x1344)
def usb_pullup(m):
    m.ioset(U + 0x10, 0x48000000)
    m.io(IC, 0x2000000)


IRQS = [0, 1 << 25, 0x80000000, 0x40000000, 0x20000000, 0x800000, 0x400000, 0x200000, 0x180000, 0x100000, 0x3F00, 0x100, 0x200, 0x400, 0x800, 0x1000, 0x2000, 0x3F, 1, 2, 4, 8, 16, 32, 1 << 26, 1 << 26 | 0x401, 1 << 18]


@case(0xF06, io={SR: lambda k, s: IRQS[dice(s) % len(IRQS)] | (dice(s, 'x') & 0x04003F3F if dice(s, 'y') % 3 == 0 else 0)}, trials=600)
def usb_irq(m):
    v = m.io(SR)
    m.io(IC, 0xFEFBFFFF)
    m.b[0xAC] = 0
    if v == 0 or v & 1 << 25:
        m.call(0xEEC)
        return
    if v >> 29:
        if v >> 31:
            m.call(0xEEC), m.call(0x12FC)           # bus reset
        elif v >> 30 & 1:
            m.call(0x1326)                          # suspend
        else:
            m.call(0xEEC), m.call(0x1332)
    elif v >> 19 & 31:
        if v >> 23 & 1:
            m.call(0x181E)                          # SETUP
        elif v >> 22 & 1:
            m.call(0x18A6)
        elif v >> 21 & 1:
            m.call(0x194C)
        else:
            m.io(IC, 0x180000)
            m.call(STALL, 0)
    elif v >> 8 & 0x3F:
        for k, f in enumerate((0xEBE, 0xEB2, 0xEA0, 0xE94, 0xE88, 0xE7C)):
            if v >> 8 + k & 1:
                m.call(f)
    elif v & 0x3F:
        for k, f in enumerate((0xE72, 0xE68, 0xE5E, 0xE54, 0xE4A, 0xE40)):
            if v >> k & 1:
                m.call(f)
    if v >> 26 & 1 and m.io(U) >> 30 & 1:
        m.call(0x1358)


@case(0x12FC)
def bus_reset(m):
    m.io(IC, 0xFFFFFFFF)
    m.w[F], m.w[0x12E0] = 1, 0
    m.io(U + 0xC, 0)
    m.call(STALL, 0)
    for k in range(1, 7):
        m.call(0x117A, k)


@case(0x1326)
def bus_suspend(m): m.w[F] |= 2


@case(0x1332)
def bus_resume(m):
    m.w[F] |= 4
    m.io(IC, 0x20000000)


@case(0x100E, io={0x40060010: lambda k, s: 5 + dice(s) % 4})
@case(0x101E, io={0x40060010: lambda k, s: dice(s) % 5})
def clock_wait(m): m.io(0x40060010)


@case(0x1078)
def remote_wakeup(m):
    m.io(U + 0x14, 6)
    m.call(0x101E)
    m.io(U + 0x14, 5)
    m.call(0x100E)
    m.ioclr(U + 0x14, 4)


@case(0x1096, io={0x4006000C: lambda k, s: 0x10 if k > dice(s) % 3 else 0})
def slow_clock(m):
    m.io(U, 0)
    m.io(0x4006000C, 1)
    while not m.io(0x4006000C) & 0x10:
        pass
    m.io(0x40060010, 0)
    m.ioclr(0x40060004, 0x8000)
    m.io(0x40060000, m.io(0x40060000) & 0x0FFFFFEE)
    m.io(U, 0xB0000040)


SCB = 0x40032040


@case(0x10C2, setup=lambda m, r: (pick(m, r, 0x26, 0, 0, 1), pick(m, r, 0xAC, 0, 0, 0, 1), m.w.__setitem__(0x12E0, r.choice([0, 1])), m.w.__setitem__(F, r.getrandbits(32) & ~0x40080 | r.choice([0, 0x80, 0x40080, 0x40080]))),
      io={SR: lambda k, s: (1 << 30 if dice(s, 'l') % 3 == 0 and k < 1 or dice(s, k) % 2 else 0) if k < 40 else 0}, steps=9000000, trials=60)
def usb_sleep(m):
    """bus suspended: stop the clocks until a wake pin or the host; woken by a key, call the host if it allowed that"""
    m.w[F] &= ~2
    if m.b[0x26] == 1:
        return
    if m.b[0xAC]:
        for _ in range(620000):
            m.io(0x4001000C, 0x5AFA55AA)
            if not m.io(SR) >> 30 & 1:
                return
        if not m.io(SR) >> 30 & 1:
            return
    m.io(U + 0x10, m.io(U + 0x10) & 0xB7FFFFFF)
    m.call(0xDBA), m.call(0x7F78, 10), m.call(0x1096)
    if m.b[0xAC] == 0 or m.io(SR) >> 30 & 1:
        m.io(SCB, 4)
        m.b[0xAC] = 1
        m.call(0xEEC)
        m.h[0x108] = 100
        if m.w[F] & 0x40080 == 0x40080:
            m.w[F] &= ~0x40000
            if m.w[0x12E0] == 1:
                m.call(0x1078)
                return
        if m.io(SR) >> 30 & 1:
            m.w[F] |= 2
    m.call(0xEEC)


# ------------------------------------------------------------ interrupt controller and wake pins
IRQ = lambda r: r.choice([0, 7, 31, 0xFFFFFFFF])   # noqa: E731


def nvic(reg):
    def fn(m, n):
        if n < 1 << 31:
            m.io(reg, 1 << (n & 31))
    return fn


for _a, _r in ((0x1274, 0xE000E100), (0x1286, 0xE000E180), (0x98C, 0xE000E180), (0x12A2, 0xE000E280)):
    case(_a, args=[IRQ])(nvic(_r))


def wake_irq(port, bits, irq):
    def fn(m):
        m.call(0x12A2, irq)
        m.io(port + 0x20, bits)
        m.w[F] |= 0x40000
        m.call(0x1286, irq)
    return fn


case(0xD24)(wake_irq(P0, 0xC0400, 31))
case(0xD46)(wake_irq(P1, 0x8C006, 30))
case(0xD68)(wake_irq(P3, 0x80000, 28))


def wake_on(m, port, bits, irq, falling=0, both=0, cd=True):
    m.ioclr(port + 4, bits)
    m.call(0x7F78, 10)
    m.io(port + 0xC, 0), m.io(port + 0x14, falling)
    if cd:
        m.io(port + 0x10, both)
    m.io(port + 0x20, 0xFFFFFFFF), m.io(port + 0x18, bits)
    m.call(0x12A2, irq), m.call(0x1274, irq)


@case(0xD8C)
def wake_p1_1_only(m): wake_on(m, P1, 2, 30, 2, 0)


@case(0xDBA)
def wake_pins(m):
    """P0.10, P1.1, P1.2 (purpose unknown) on both edges, the six key rows on a rising edge"""
    wake_on(m, P0, 0xC0400, 31, 0, 0x400), wake_on(m, P1, 0x8C006, 30, 0, 6), wake_on(m, P3, 0x80000, 28, cd=False)


@case(0xD0A)
def usb_off(m):
    m.io(U + 0x10, 0)
    m.ioset(U + 0x10, 0x80000000)
    m.call(0x1286, 1)


@case(0xC5E)
def usb_start(m):
    for a in (0x1A36, 0x1D9C, 0x14052, 0x13FA8):
        m.call(a)
    m.ioset(0x4005E000, 0x10)
    m.call(0x12A2, 1), m.call(0x1274, 1)
    for k in range(1, 7):
        m.call(0xC4C, k, 0x40 * k if k < 4 else (0x100, 0x140, 0x180)[k - 4])
        m.w[0x260 + 4 * k] = 0x40 * k
    for k in range(7):
        m.w[0x27C + 4 * k] = 0x40
    m.io(U, 0xB0000040), m.io(U + 0x14, 2)
    m.call(0x7F8A, 50)
    m.io(U + 0x10, 0xF8000004), m.io(U + 0x64, 0x80000000), m.io(U + 0x6C, 0x2001)


# ------------------------------------------------------------ control requests
def req(*types):
    def fn(m, r):
        b = m.b
        b[0x12D8] = r.choice(types + types + types + (r.randrange(256),))
        b[0x12D9] = r.choice([0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, r.randrange(256)])
        b[0x12DA], b[0x12DB] = r.choice([0, 0, 1, 1, 2]), r.choice([0, 1, 2, 3, 3])
        b[0x12DC], b[0x12DD] = r.choice([0, 1, 2, 3, 4, 5, 6, 0x81, 0x83, 0x80, r.randrange(256)]), r.choice([0, 0, 1])
        m.w[0x12E0], b[0x12FD] = r.choice([1, 1, 1, 0]), r.randrange(2)
        m.w[F] = r.getrandbits(32)
    return fn


def st0(m, flag=0x10000, n=0):                      # [0x12E8]: 0x10000 status stage only, 0x8000 data stage
    m.w[F] |= flag
    m.call(ACK, 0, n)


@case(0x1362, setup=req(1), trials=200)
def set_interface(m):
    if m.w[0x12E0] == 1:
        for k in range(7):
            m.b[HALT + k] = 0
        if m.b[0x12DC] < 4 and m.b[0x12DA] == 0:
            m.b[IDLE + m.b[0x12DC]] = 0
            m.call(0x116C, None)
            return st0(m)
    m.call(STALL, 0)


@case(0x13AA, setup=req(0x81), trials=200)
def get_interface(m):
    if m.w[0x12E0] == 1 and m.b[0x12D8] == 0x81 and m.b[0x12DC] < 4:
        m.call(PMW, 0, m.b[IDLE + m.b[0x12DC]])
        return st0(m, 0x8000, 1)
    m.call(STALL, 0)


@case(0x13E6, setup=req(0), io={U + 0x10: lambda k, s: dice(s)}, trials=200)
def set_configuration(m):
    v = m.b[0x12DA]
    if m.w[F] >> 5 & 1 and v < 2:
        m.w[0x12E0] = v
        if v == 0:
            m.w[F] |= 0x10
            for k in range(1, 7):
                m.b[HALT + k] = 1
                m.call(0x117A, k)
        else:
            m.w[F] &= ~0x10
            for k in range(7):
                m.b[HALT + k] = 0
                if k:
                    m.call(0x118C, k)
                    if m.io(U + 0x10) >> k - 1 & 1:
                        m.call(ACK, k, 0)
        return st0(m)
    m.call(STALL, 0)


@case(0x147A, setup=req(0x80))
def get_configuration(m):
    m.call(PMW, 0, m.w[0x12E0])
    if m.w[0x12E0] == 1:
        for k in (1, 2, 3, 4, 6):
            m.call(0x118C, k)
    m.w[0x1C] = 0
    st0(m, 0xC000, 1)


@case(0x14BA)
def set_descriptor(m): m.call(STALL, 0)


@case(0x14C4, args=[lambda r: r.randrange(256)] * 4, ret=32)
def le32(m, a, b, c, d): return a | b << 8 | c << 16 | d << 24


@case(0x14D6, run=[0x14C4], setup=lambda m, r: (m.h.__setitem__(0x12DE, r.choice([0, 8, 0x12, 0x40, 0xFF])), m.w.__setitem__(0x1C, r.choice([0, 0x12, 0x40, 0x41, 0x100])), m.w.__setitem__(0x18, r.choice([0x145B0, 0x20001300])), m.w.__setitem__(0x2C, r.choice([0, 0x40]))), trials=200)
def descriptor_part(m):
    n = m.w[0x1C] = min(m.h[0x12DE], m.w[0x1C])
    if n == 0:
        m.call(ACK, 0, 0)
        if m.w[0x2C] != 0x40:
            m.ioset(CTL, 0x10000000)
        else:
            m.w[0x2C] = 0                             # a full last packet is followed by an empty one
        return
    p = m.w[0x18]
    for k in range(16):
        m.call(PMW, 4 * k, m.rd(p + 4 * k, 4))
    m.w[0x2C] = n
    if n > 0x3F:
        m.call(ACK, 0, 0x40)
        m.w[0x18] = p + 0x40
        m.w[0x1C] = n - 0x40
    else:
        m.call(ACK, 0, n)
        m.w[0x1C] = 0


def desc_setup(m, r):
    k = r.randrange(18)
    m.b[0x12DB], m.b[0x12DC], m.b[0x12DA] = (m.f8(0x14554 + 12 * k + j) for j in range(3))
    if r.random() < .2:
        m.b[0x12DB] = r.randrange(256)


@case(0x1566, setup=desc_setup, trials=200)
def get_descriptor(m):
    """18 entries of 12 bytes at 0x14554: type, interface, index, 0, length, address"""
    for k in range(18):
        e = 0x14554 + 12 * k
        if (m.b[0x12DB], m.b[0x12DC], m.b[0x12DA]) == (m.f8(e), m.f8(e + 1), m.f8(e + 2)):
            m.w[0x1C], m.w[0x18] = m.rd(e + 4, 2), m.rd(e + 8, 4)
            m.w[F] |= 0x8000
            m.call(0x14D6)
            return
    m.call(STALL, 0)


@case(0x15CA, setup=req(0))
def set_address(m):
    v = m.b[0x12DA]
    m.w[F] = m.w[F] & ~0x20 | 0x40 | (0x20 if v else 0)
    m.b[0x12E4] = v
    st0(m)


def ep_ok(n): return n < 5 or n == 6


@case(0x1600, setup=req(0, 2), trials=300)
def set_feature(m):
    b = m.b
    t = b[0x12D8]
    if t & 0x80:
        m.call(STALL, 0)
    if t & 0x7F == 0:
        if b[0x12DA] == 1:                          # remote wake-up allowed
            st0(m, 0x10180)
    elif t & 0x7F == 2:
        n = b[0x12DC] & 0x7F
        if b[0x12DA] == 0 and n and ep_ok(n) and m.w[0x12E0] == 1:
            b[HALT + n] = 1
            m.call(STALL, n)
            st0(m)
    else:
        m.call(STALL, 0)


@case(0x1674, setup=req(0, 2), trials=300)
def clear_feature(m):
    b = m.b
    t = b[0x12D8]
    if t & 0x80:
        m.call(STALL, 0)
    n = b[0x12DC] & 0x7F
    if t & 0x7F == 0:
        if b[0x12DA] == 1:
            m.w[F] &= ~0x80
            st0(m, 0x10100)
    elif t & 0x7F == 2 and b[0x12DA] == 0:
        if n == 0:
            if m.w[F] >> 5 & 1:
                b[HALT] = 0
                st0(m)
        elif ep_ok(n) and m.w[0x12E0] == 1:
            b[HALT + n] = 0
            st0(m)


@case(0x1724, setup=req(0x80, 0x81, 0x82), trials=300)
def get_status(m):
    b = m.b
    t = b[0x12D8]
    if not t & 0x80:
        m.call(STALL, 0)
    n = b[0x12DC] & 0x7F
    if t & 0x7F == 0:
        m.call(PMW, 0, 2 if m.w[F] >> 7 & 1 else 0)
    elif t & 0x7F == 1 and m.w[0x12E0] == 1 and b[0x12DD] == 0 and b[0x12DC] < 4:
        m.call(PMW, 0, 0)
    elif t & 0x7F == 2 and ep_ok(n):
        m.call(PMW, 0, b[HALT + n])
    else:
        return
    st0(m, 0x8000, 2)


@case(0x17C0, setup=req(0), trials=200)
def standard_request(m):
    T = {0: 0x1724, 1: 0x1674, 3: 0x1600, 5: 0x15CA, 6: 0x1566, 7: 0x14BA, 8: 0x147A, 9: 0x13E6, 10: 0x13AA, 11: 0x1362}
    q = m.b[0x12D9]
    m.call(T[q]) if q in T else m.call(STALL, 0)


@case(0x1D56, setup=req(0), trials=200)
def class_request(m):
    T = {1: 0x1CDC, 2: 0x1BE4, 3: 0x1BA4, 9: 0x1B72, 10: 0x1B02, 11: 0x1AB8}
    q = m.b[0x12D9]
    m.call(T[q]) if q in T else m.call(STALL, 0)


@case(0x181E, outs={}, setup=lambda m, r: m.w.__setitem__(0x34, r.getrandbits(32) & ~(0x40 if r.random() < .7 else 0)), io={SR: lambda k, s: 0x40000 if dice(s) % 4 == 0 else 0}, trials=200)
def setup_packet(m):
    m.io(IC, 0x1980000)
    m.call(0x118C, 0)
    if m.io(SR) >> 18 & 1:
        m.io(IC, 0x40000)
    else:
        m.w[F] &= ~0x18000
        m.call(PMR, 0)
        v = m.w[0x34]
        m.call(PMR, 4)
        m.w[0x12D8] = v
        m.w[0x12DC] = m.w[0x34]
        if v & 0x60 in (0, 0x20):
            return m.call(0x17C0 if v & 0x60 == 0 else 0x1D56) and None
    m.call(STALL, 0)


@case(0x1A36)
def usb_state_clear(m):
    for a in [*range(0x10, 0x17), *range(0x20, 0x26), *range(0x12D8, 0x12E0)]:
        m.b[a] = 0
    m.w[0x12E0] = m.b[0x12E4] = 0
    m.w[F] |= 0x20000


@case(0x1D9C)
def hid_state_clear(m): m.b[0x12FC], m.b[0x12FD], m.b[0x12FE], m.w[0x1340] = 0x7D, 1, 0, 0


H = 0x1340


@case(0x1AB8, setup=req(0x21), trials=200)
def set_protocol(m):
    b = m.b
    if b[0x12D8] == 0x21:
        m.w[H] |= 0x1000
        if b[0x12DC] < 3:
            if b[0x12DA] == 0:
                m.w[H] &= ~0xC00
            b[0x12FD] = b[0x12DA]
            return st0(m)
    m.call(STALL, 0)


@case(0x1B02, setup=req(0x21), trials=200)
def set_idle(m):
    if m.b[0x12D8] == 0x21:
        m.w[F] |= 0x10000
        m.w[H] |= 0x800
        if m.b[0x12DC] < 4:
            m.b[0x12FC] = m.b[0x12DB]
            m.call(ACK, 0, 0)
            return
    m.call(STALL, 0)


@case(0x1B3E)
def feature_report_waits(m):
    m.b[0x12FE] = 1
    m.call(ACK, 0, 0)


@case(0x1B50)
def output_report_waits(m):
    m.w[H] |= 0x200
    st0(m)


@case(0x1B72, setup=req(0x21), trials=200)
def set_report(m):
    if m.b[0x12D8] == 0x21 and m.b[0x12DC] in (0, 3) and m.b[0x12DB] in (2, 3):
        m.call(0x1B50 if m.b[0x12DB] == 2 else 0x1B3E)
    else:
        m.call(STALL, 0)


@case(0x1BA4, setup=req(0xA1), trials=200)
def get_protocol(m):
    b = m.b
    if b[0x12D8] == 0xA1:
        if not m.w[H] >> 12 & 1:
            b[0x12FD] = 1
        if b[0x12DC] < 3:
            m.call(PMW, 0, b[0x12FD])
            return st0(m, 0x8000, 1)
    m.call(STALL, 0)


@case(0x1BE4, setup=req(0xA1), trials=200)
def get_idle(m):
    if m.b[0x12D8] == 0xA1:
        m.w[H] |= 0x800
        if m.b[0x12DC] == 0:
            m.call(PMW, 0, m.b[0x12FC])
            return st0(m, 0x8000, 1)
    m.call(STALL, 0)


def empty_report(n):
    def fn(m):
        m.w[0x1C] = 0
        st0(m, 0x8000, n)
    return fn


case(0x1C24)(empty_report(5))
case(0x1C42)(empty_report(5))
case(0x1CBE)(empty_report(8))


@case(0x1C60)
def get_config_answer(m):
    m.b[0x3C] |= 2
    for k in range(16):
        m.call(PMW, 4 * k, m.w[0x1300 + 4 * k])
    st0(m, 0x8000, 0x40)


@case(0x1C9C)
def get_led_report(m):
    m.call(PMW, 0, m.b[0x12EC])
    st0(m, 0x8000, 1)


@case(0x1CDC, setup=req(0xA1), trials=400)
def get_report(m):
    b = m.b
    if b[0x12D8] == 0xA1 and m.w[0x12E0] == 1:
        k = {(0, 1): 0x1CBE, (0, 2): 0x1C9C, (0, 3): 0x1C60, (3, 3): 0x1C60}.get((b[0x12DC], b[0x12DB]))
        if b[0x12FD] == 1 and b[0x12DB] == 1:
            k = {1: 0x1C42, 2: 0x1C24}.get(b[0x12DC], k)
        if k:
            m.call(k)
            return
    m.call(STALL, 0)


# ------------------------------------------------------------ timers, sleep, resets
@case(0x900, setup=lambda m, r: (pick(m, r, 1, 0, 1, 2), pick(m, r, 0, 0, 2, 3)))
def tick(m):
    """SysTick, every 0.5 ms"""
    b = m.b
    b[0x11B] = b[4] = 1
    for f in (0xDD44, 0xDFF4, 0xEFF8, 0x6300, 0x4B38, 0x13BBA):
        m.call(f)
    b[1] += 1
    if b[1] > 1:
        b[1], b[0x68], b[3] = 0, 1, 1
    b[0] += 1
    if b[0] > 3:
        b[0], b[2] = 0, 1
        m.call(0xE00C), m.call(0xF010)


@case(0x962, io={0x4006002C: lambda k, s: dice(s) % 2 << 3})
def low_voltage_irq(m):
    m.io(0xE000E280, 1)
    if m.io(0x4006002C):
        m.b[0x26] = 1
    m.io(0x4006002C, 0)


@case(0xBA8, setup=lambda m, r: (pick(m, r, 0xA, 0, 1, 2, 3, 4), pick(m, r, 0xB, 0, 254, 255)), trials=120)
def colour_steps(m):
    """no caller: 256 steps each of four fixed colours"""
    s, n = m.b[0xA], m.b[0xB]
    if s > 3:
        return
    if n == 255:
        m.b[0xB], m.b[0xA] = 0, (s + 1) % 4
    else:
        m.w[0xC], m.b[0xB] = (0x100, 0xFF0000, 0xFF00, 0x10000)[s], n + 1


def nrf_sleep_setup(m, r):
    m.w[0x10C] = r.choice([0, 0, 0, 1])
    for a, v in ((5, (1, 1, 1, 0)), (0xE0, (0, 0, 1)), (0x141, (0, 0, 1)), (0xEE, (1, 1, 0)), (0x99, (0, 0, 1)), (0x9B, (0, 0, 4)), (0x48, (0, 0, 1)), (0x10E, (0, 1))):
        pick(m, r, a, *v)
    m.w[0xFA] = r.choice([0, 1, 5])
    m.w[0x100] = r.choice([0, 1, 1, 600])


@case(0x804, setup=nrf_sleep_setup, trials=500)
def nrf_main(m):
    """no caller: main loop part of the nRF24 build, with its own sleep"""
    b = m.b
    if m.h[0x10C]:
        return
    m.call(0x51CC)
    if b[5] == 0:
        return
    b[5] = 0
    if m.h[0xFA]:
        m.h[0xFA] -= 1
        if m.h[0xFA] == 0:
            b[0x164] = 1
    if m.w[0x100] == 0:
        return
    if not (b[0xE0] or b[0x141]) and b[0xEE] and not (b[0x99] or b[0x9B] or b[0x48]):
        m.w[0x100] -= 1
    if m.w[0x100] and b[0x10E] == 0:
        return
    m.io(0xE000E010, 0)
    for f, *a in ((0x98C, 0x13), (0x13764,), (0x13782,), (0x60C0,), (0x386C,), (0x39B0,)):
        m.call(f, *a)
    m.io(0x40010000, m.io(0x40010000) & 0xFFFFFFFE | 0x5AFA0000)
    m.call(0xB45C), m.call(0x7C66), m.call(0xDBA)
    m.io(U + 0x10, m.io(U + 0x10) & 0xB7FFFFFF)
    m.call(0x7F78, 10), m.call(0x1096)
    m.io(0x40060010, (m.io(0x40060010) & ~7) + 2)
    m.io(SCB, 2), m.io(SCB, 0)
    for f in (0xEEC, 0x8E54, 0x1368E, 0x6F58, 0x7C90, 0x4380):
        m.call(f)
    m.h[0x10A] = 0x118


WD = (0x4001000C, 0x5AFA55AA)
ER, PG, BUF = 0x137E0, 0x13814, 0x21EC
IN = {PG: (2, 0x400)}


def program(m, page, data, erase=True, wd=True):
    for k, v in enumerate(data):
        m.b[BUF + k] = v
    if erase:
        m.call(ER, page)
    m.call(PG, page, 0x400, bytes(data))


@case(0x1DC0, ins=IN)
def reset_pages(m):
    """light profiles from the copy at 0x7000, both key maps erased to 0, options cleared; macros, effect and custom picture stay"""
    m.io(*WD), m.call(ER, 0x8000), m.io(*WD), m.call(ER, 0x8400)
    for p in (0x8000, 0x8400):
        m.io(*WD)
        program(m, p, [m.f8(p - 0x1000 + k) for k in range(0x400)], False)
    for p in (0x9400, 0xAC00):
        m.io(*WD)
        program(m, p, bytes(0x400))
    m.io(*WD)
    m.call(ER, 0x9000)
    d = bytearray(0x400)
    d[6] = d[8] = 2                                 # sleep after five minutes, debounce setting 2
    program(m, 0x9000, d, False)


@case(0x1EF4, ins=IN)
def clear_maps(m):
    for p in (0x9400, 0xAC00):
        m.io(*WD)
        program(m, p, bytes(0x400))


@case(0x1EAE, args=[lambda r: r.choice([0x8000, 0x9000, 0x9400, 0xAC00]), 0x20001300, lambda r: r.randrange(0x380), lambda r: r.randrange(0x80)], ins=IN)
def patch_page(m, page, src, off, n):
    d = bytearray(m.f8(page + k) for k in range(0x400))
    d[off:off + n] = bytes(m.rd(src + k) for k in range(n))
    program(m, page, d)


# the bootloader branch of these two is left alone on purpose: the trials never reach it
@case(0x18A6, setup=lambda m, r: (pick(m, r, 0x12FE, 0, 1, 2, 2, 4), m.h.__setitem__(0x12DE, r.choice([0, 8, 64]))), trials=200)
def control_in_done(m):
    m.io(IC, 0x400000)
    if m.b[0x12FE] == 2:
        m.b[0x12FE] = 4
    if m.w[F] >> 6 & 1:                             # the new address counts after the status stage
        m.w[F] &= ~0x40
        m.io(U + 0xC, m.b[0x12E4])
        m.call(STALL, 0)
        m.w[F] &= ~0x10000
    elif m.h[0x12DE] == 0 or m.w[F] >> 16 & 1:
        m.call(STALL, 0)
    else:
        m.call(0x14D6)
        m.w[F] &= ~0x10000


@case(0x194C, setup=lambda m, r: (pick(m, r, 0x12FE, 1, 1, 0, 2), pick(m, r, 0xB0, 2, 2, 0), pick(m, r, 0xB2, 1, 1, 0), m.h.__setitem__(0xBC, r.choice([0, 1, 9]))), trials=400,
      io={SR: lambda k, s: dice(s)})
def control_out_done(m):
    """data stage of SET_REPORT: a configuration packet or the host's lock lights"""
    b = m.b
    m.io(IC, 0x200000)
    if b[0x12FE] == 1:
        for k in range(16):
            m.call(PMR, 4 * k)
            m.w[0x1300 + 4 * k] = m.w[0x34]
        b[0x12FE] = 2
        b[0x3C] |= 1
        if b[0xB0] == 2 and b[0xB2]:                # live colours are drawn right here: 16 times position, R, G, B
            b[0x3C] &= 0xFE
            for k in range(16):
                p, *c = (b[0x1300 + 4 * k + j] for j in range(4))
                led = m.f8(0x15120 + p)
                for t, v in zip((0x179C, 0x18C2, 0x19E8), c):
                    m.h[t + 2 * led] = v
            m.h[0xBC] -= 1
            if m.h[0xBC] == 0:
                b[0xB0] = 3
    elif m.w[H] >> 9 & 1:
        m.w[H] &= ~0x200
        m.call(PMR, 0)
        b[0x12EC] = m.w[0x34]
        m.w[H] |= 0x2000
    if m.w[F] >> 15 & 1:
        if not m.io(SR) >> 24 & 1:
            m.ioset(CTL, 1 << 27)
    else:
        m.call(ACK, 0, 0)
    m.w[F] &= ~0x8000
