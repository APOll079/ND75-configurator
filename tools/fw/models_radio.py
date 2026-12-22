"""Models of the radio module link (UART frames, 0x4316-0x5644, 0x13ACC-0x13BDE),
the LED matrix scan (0x5D04-0x611C), the live bars (0x6300-0x66D0) and the unused
nRF24 driver (0x4B98-0x559A). See difftest.py.

Transmit: one frame at a time from 0x260E, length [0x25D]; [0xDC] is "line idle",
[0xE4] "module busy". Every report class has a pending flag; 0x4448 takes the
first one in a fixed order. Receive: bytes at 0x25EC, count [0x25B].
"""
from difftest import case, dice
from models_panel import P0, P1, P2, P3, hi, lo, out, inp

QD = 0xF092
U8 = lambda r: r.randrange(256)                     # noqa: E731


def zero(m, a, n):
    for k in range(n):
        m.b[a + k] = 0


# ------------------------------------------------------------ small ones
@case(0x4316, setup=lambda m, r: m.h.__setitem__(0xBE, r.choice([0, 1999, 2000, 2001])))
def upload_watchdog(m):
    m.h[0xBE] += 1
    if m.h[0xBE] > 2000:                            # 2 s without a packet: forget the transfer
        zero(m, 0x1300, 64)
        m.h[0xBE], m.b[0x3C], m.b[0xB0], m.b[0xB8] = 0, 0, 0, 0


@case(0x434A, args=[lambda r: r.choice([0, 5, 31, 0xFFFFFFFF])])
def irq_off(m, n):
    if n < 1 << 31:
        m.io(0xE000E180, 1 << (n & 31))


@case(0x4380, setup=lambda m, r: (m.b.__setitem__(0xEE, r.choice([0, 1, 2, 3, 4, 255])), m.b.__setitem__(0xEB, r.choice([0, 1, 1]))))
def sleep_timer(m):
    """sleep setting: 0 never, 1 one minute, 2 five, 3 thirty; not linked: 10 s"""
    if m.b[0xEE]:
        if m.b[0xEE] not in (1, 3):
            m.b[0xEE] = 2
        m.w[0x100] = {1: 600, 2: 3000, 3: 18000}[m.b[0xEE]]
    if m.b[0xEB] == 0:
        m.w[0x100] = 100


def link_picture(m):
    if m.b[0xDE] in (1, 2):
        m.w[0x1C0] = 0x13B6C4 if m.b[0xDE] == 2 else 0x120874


LK = lambda m, r: m.b.__setitem__(0xDE, r.randrange(3))  # noqa: E731


@case(0x43B2, setup=LK)
def show_pairing(m):
    m.b[0x1D9], m.b[0x1E4] = 8, 2
    m.call(QD, 0x48)
    link_picture(m)
    m.call(QD, 0x46)
    m.b[0xE1] = 0
    m.h[0x1F4] = m.h[0x1F6] = 0
    m.h[0x6E] = 0


@case(0x49F8, setup=LK)
def show_linking(m):
    m.b[0x1D9], m.b[0x1E4] = 8, 3
    m.call(QD, 0x48)
    link_picture(m)
    m.call(QD, 0x42)
    m.h[0x1F4] = m.h[0x1F6] = 0


@case(0x43F8)
def blink_pairing(m): m.h[0x168], m.b[0x154], m.b[0xE0], m.b[0xE1] = 100, 0, 1, 0


@case(0x440E)
def blink_reset(m): m.b[0x154], m.b[0xE2], m.h[0xF8] = 0, 1, 200


@case(0x4B28)
def blink_linking(m): m.h[0xF6], m.b[0xF0], m.b[0xE1] = 250, 0, 1


@case(0x4420, setup=lambda m, r: m.b.__setitem__(0x25D, r.choice([0, 3, 10, 16, 34])))
def save_for_retry(m):
    n = m.b[0x25D]
    m.b[0xF1] = n
    for k in range(n):
        m.b[0x1417 + k] = m.b[0x260E + k]
    m.b[0xF2], m.b[0xF3] = 2, 6


@case(0x4A38, args=[lambda r: r.choice([0, 5, 6, 25, 26, 50, 51, 75, 76, 95, 96, 100])], setup=lambda m, r: m.b.__setitem__(0xED, r.choice([5, 50, 200])))
def set_battery(m, v):
    if m.b[0xED] != v:
        m.b[0xED] = v
        m.b[0xEC] = sum(v >= t for t in (6, 26, 51, 76, 96))
        m.call(0x10764, 5)


def ask(m, v): m.b[0xE9], m.b[0xFD] = 1, v


@case(0x4A82)
def ask_usb(m): ask(m, 0x11)


@case(0x4A90)
def ask_24g(m): ask(m, 0x30)


@case(0x4AF4)
def ask_reset(m): ask(m, 0x52)


@case(0x4A9E, setup=lambda m, r: m.b.__setitem__(0xDF, r.choice([1, 2, 4, 8, 16, 0, 3])))
def ask_bluetooth(m):
    m.b[0x25D] = 3
    ask(m, {1: 0x31, 2: 0x32, 4: 0x33, 8: 0x34, 16: 0x35}.get(m.b[0xDF], 0x31))


@case(0x4B38, setup=lambda m, r: (m.b.__setitem__(0xF4, r.choice([0, 1, 2])), m.b.__setitem__(0xDC, r.choice([0, 1]))))
def line_idle_timer(m):
    if m.b[0xF4]:
        m.b[0xF4] -= 1
        if m.b[0xF4] == 0 and m.b[0xDC] == 0:
            m.b[0xDC] = 1


# ------------------------------------------------------------ the frame pump
def frame(m, data, total=True, save=True):
    if total:
        data = data + [sum(data) & 255]
    m.b[0x25D], m.b[0x25C] = len(data), 0
    for k, v in enumerate(data):
        m.b[0x260E + k] = v
    if save:
        save_for_retry(m)
    m.b[0xDC] = 0
    m.call(0x13BDE)


ORDER = (0xE7, 0xE6, 0x58, 0x5C, 0x5A, 0x5B, 0xAE, 0xE9, 0xEA, 0x59, 0x5D, 0xE8, 0xE5, 0x142)


def pump_setup(m, r):
    b = m.b
    b[0xDC], b[0xE4] = r.choice([1, 1, 1, 0]), r.choice([0, 0, 0, 1])
    for a in ORDER:
        b[a] = 0
    for a in r.sample(ORDER, r.choice([0, 1, 1, 1, 2, 3])):
        b[a] = 1
    b[0xE3], b[0xDE], b[0x49], b[0xDD], b[0xF1] = r.choice([0, 0, 1]), r.choice([0, 1, 2, 2]), r.choice([0, 1]), r.choice([0, 7]), r.choice([0, 3, 16])
    b[0x25E], b[0x25B] = r.choice([0, 1, 1]), r.choice([3, 3, 3, 0, 2, 6, 9, 12, 34, 34, 20])
    b[0xEB], b[0x1499], b[0x25D] = r.choice([0, 1]), r.choice([0x20, 0xB, 7, 0x80]), r.randrange(35)
    k = r.randrange(12)
    if k < 10:
        a = r.choice([0x61, 0x5B, 0x5B, 0x5B, 0x5A, 0x5C])
        v = r.choice([0x0D, 0x43, 0x42, 0x21, 0x22, 0x23, 0x31, 0x32, 0x33, 5, 0x44])
        b[0x25EC], b[0x25ED], b[0x25EE] = a, v, r.choice([a + v, a + v, a + v, 10])
        if a == 0x61:
            b[0x25ED], b[0x25EE] = 13, 10


@case(0x4448, run=[0x4420], setup=pump_setup, trials=9000)
def frame_pump(m):
    b = m.b
    if b[0xDC] and not b[0xE4]:
        k = next((a for a in ORDER if b[a]), None)
        wireless = b[0xDE] != 0
        if k in (0x58, 0x5C, 0x5A, 0x5B, 0xAE, 0x59, 0x5D) and not wireless:
            return                                  # in USB mode a waiting report also stops the receiver
        if k in (0x58, 0xE9, 0xEA) and b[0xE3]:
            b[0xE7] = 1                             # link down: ask for it instead, keep the report
            return
        if k is not None:
            b[k] = 0
        if k == 0xE7:
            frame(m, [0xA6, 0, 0xA6], False, False)
            m.call(0x7FA4, 3)
        elif k == 0xE6:
            frame(m, [0x61, 13, 10], False, False)
        elif k == 0x58:
            frame(m, [0xA1] + [b[0x99 + i] for i in range(8)])
        elif k == 0x5C:
            frame(m, [0xA2] + [b[0x1381 + i] for i in range(14)])
        elif k == 0x5A:
            frame(m, [0xA3, b[0x75], b[0x76]])
        elif k == 0x5B:
            frame(m, [0xA4, b[0x71]])
        elif k == 0xAE:
            frame(m, [0xA5, 0x10 if b[0x49] else 0])
        elif k == 0xE9:
            frame(m, [0xA6, b[0xFD]])
        elif k == 0xEA:
            frame(m, [0xA7, b[0xED]])
        elif k == 0x59:
            frame(m, [0xA8] + [b[0x8D + i] for i in range(5)])
        elif k == 0x5D:
            frame(m, [0xAB] + [b[0x81 + i] for i in range(3)])
        elif k == 0xE8:                             # the name, 7 bytes from flash
            n = b[0xDD]
            frame(m, [0xA9, n] + [m.f8(0x148CC + i) for i in range(n)])
        elif k == 0xE5:                             # retry
            n = b[0xF1]
            frame(m, [b[0x1417 + i] for i in range(n)], False, False)
        elif k == 0x142:                            # reply to a configuration frame: sent once, never retried
            frame(m, [0x91] + [b[0x1479 + i] for i in range(32)], True, False)
    receive(m)


def receive(m):
    b = m.b
    if b[0x25E] == 0:
        return
    b[0xE3] = 0
    x, y, z = (b[0x25EC + i] for i in range(3))
    if (x, y, z) == (0x61, 13, 10):                 # acknowledged
        for a in (0xF2, 0xE5, 0xF3, 0xE3, 0xE7, 0x25EC, 0x25ED, 0x25EE, 0x25E):
            b[a] = 0
        if b[0x25B] == 3:
            b[0x25B] = 0
    elif (x, y, z) == (0x5B, 0x43, 0x9E):
        b[0x25B] = b[0x25E] = 0
    elif (x, y, z) == (0x5B, 0x42, 0x9D) and b[0x25B] == 3:
        b[0x25B] = b[0x25E] = b[0xE3] = b[0xF2] = 0
        b[0xE6] = 1
    elif x + y == z and b[0x25B] == 3:
        b[0x25B] = b[0x25E] = 0
        b[0xE6] = 1
        if x == 0x5A and b[0xDE]:
            if y < 8:
                b[0x12EC] = y                       # host LEDs; anything larger only means "linked"
            linked(m)
        elif x == 0x5B:
            if y == 0x21:
                m.h[0xFA] = 600
                m.call(0x440E)
            elif y == 0x22:
                m.w[0x100] = 100
            elif y == 0x23:
                m.h[0xFA] = 0
                b[0xE2] = b[0xE4] = 0
            elif y == 0x31:
                b[0xEB] = b[0xF5] = 0
                m.w[0x104] = 600
                m.call(0x43F8)
                m.call(0x43B2)
            elif y == 0x32:
                linked(m)
                b[0xE0] = b[0xE3] = 0
                m.call(0x4380)
            elif y == 0x33 and b[0xDE]:
                b[0x12EC], b[0xE3], b[0xEB] = 0, 1, 0
                m.call(0x4380)
    n = b[0x25B]
    if n > 2:
        if n in (6, 9, 12):                         # several short frames arrived together: shift one out
            b[0x25B] = n - 3
            for k in range(n - 3):
                b[0x25EC + k] = b[0x25EF + k]
            b[0x25E] = 1
        else:
            b[0x25B] = b[0x25E] = 0
            if n == 0x22 and b[0xDE] == 2:
                m.call(0x5644)
                if b[0x1499] not in (0x20, 0xB):    # battery question and live bars do not keep it awake
                    m.call(0x4380)


def linked(m):
    if m.b[0xDE] == 2 and m.b[0xEB] == 0:
        m.b[0xEF] = 15
    m.b[0xEB] = 1


# ------------------------------------------------------------ configuration frames over the radio
OPS = [2, 3, 5, 7, 9, 0xB, 0xC, 0xD, 0xF, 0x1F, 0x10, 0x12, 0x14, 0x20, 0x7F, 0x80, 0x81, 0x8F, 0x40]


def cfg_setup(m, r):
    b = m.b
    op = OPS[m.t % len(OPS)]
    b[0x25EC] = 0x81 if m.t % 50 else 0x80
    b[0x25ED] = op
    if op in (9, 0x10, 0x12, 0x14):
        b[0x25EF] = r.randrange(40)
    elif op >> 4 == 8:
        b[0x25EE], b[0x25EF] = r.choice([0, 1, 2]), r.choice([0, 0, 1])
        m.w[0xD4] = r.choice([0, 1, 2, 3, 100])
    elif op == 5:
        b[0x25F0], b[0x25F0 + 8] = r.choice([0, 1, 0x13, 0x14, 0x80, 0x90]), r.randrange(6)
        b[0x25FB] = r.randrange(4)
    elif op == 0xC:
        b[0x25F2] = 0x5A if r.random() < .7 else 0
    elif op == 0xB:
        b[0x25F0], b[0x25F1] = r.randrange(13), r.randrange(13)
        for k in range(15):
            b[0x25F3 + k] = r.randrange(8)
    b[0x4C], b[0x1E4], b[0x1DB] = r.choice([0, 1]), r.choice([0, 0, 2]), r.choice([1, 9])
    b[0x260D] = sum(b[0x25EC + k] for k in range(0x21)) + (m.t % 41 == 0)


@case(0x5644, run=[0x63C2], setup=cfg_setup, trials=4000, ins={0x1EAE: (1, lambda a: a[3])})
def radio_config(m):
    b = m.b
    if b[0x260D] != sum(b[0x25EC + k] for k in range(0x21)) & 255 or b[0x25EC] != 0x81:
        return
    D = 0x149C
    for k in range(0x20):
        b[0x1499 + k] = b[0x25ED + k]
        b[0x1479 + k] = b[0x1499 + k] if k < 3 else 0
    b[0x142] = 1
    op, idx = b[0x1499], b[0x149B]

    def raw(a, n): return bytes(b[a + k] for k in range(n))

    def words(page):
        for k in range(7):
            o = idx * 0x1C + 4 * k
            if o & 0x3FF == 0:
                m.call(0x137E0, page + o)
            m.call(0x13814, page + o, 4, 0x20000000 + D + 4 * k)
    if op == 2:
        for k in range(0x1C):
            b[0x147C + k] = m.f8(0x8F80 + k)
    elif op in (3, 0xD):
        page = 0x9400 if op == 3 else 0xAC00
        m.call(0x1EAE, page, raw(D, 4), idx << 2, 4)
        m.call(0x1EAE, page, bytes((0, 0, 0xAA, 0x55)), 0x23C, 4)
    elif op == 5:
        m.call(0x1EAE, 0x9800, raw(D, 16), 0, 16)
        e = b[0x1408] = b[D]
        if e < 0x14 or e == 0x80:
            b[0x144] = 0xFF
            for k in range(3):
                b[0x1409 + k] = b[D + 1 + k]
            for k in range(4):
                b[0x140F + k] = b[D + 8 + k]
            b[0x159] = b[D + 11] in (1, 2)
            b[0x146] = 0x14 if e in (0, 0x80) else e - 1
            b[0x155] = b[D + 9]
            m.call(0xB000)
            m.call(0xD9AC)
            b[0x157], b[0x148] = b[0x1411], 1
            m.call(0xB118)
            m.call(0xDEEE)
    elif op == 7:
        m.call(0x1EAE, 0x9000, raw(D, 28), 0, 28)
        f = [m.f8(0x9000 + k) for k in range(9)]    # the page as it is after the write
        b[0xB1] = f[0] | f[0] >> 4 | f[1] << 4 | f[1] >> 3 | f[2] << 5 | f[2] >> 2 | f[3] << 6 | f[4] << 7
        if b[0x4C] == 0:
            b[0x4F] = b[0x4F] & 0xFE | f[4] & 1
        b[0xB7], b[0xEE], b[0x51] = f[5], f[6], f[8]
        m.call(0x4380)
    elif op in (9, 0x10, 0x12, 0x14):
        words({9: 0xA000, 0x10: 0x9400, 0x12: 0xAC00, 0x14: 0x9C00}[op])
    elif op == 0xB:
        b[0xB2] = 1
        b[0xB4] = 50
        for k in range(18):
            b[0x14B9 + k] = b[D + k]
        draw_bars(m)
    elif op == 0xC:
        if b[0x149E] == 0x5A:
            for a, k in ((0x1C4, 3), (0x1C5, 4), (0x1C7, 5), (0x1C8, 6), (0x1C9, 7), (0x1CA, 8)):
                b[a] = b[D + k]
            m.call(0x7ECA)
            if b[0x1E4] == 0:
                b[0x1D9] = 1
                m.call(0x10148)
    elif op == 0xF:
        m.call(0xDE12)
    elif op == 0x1F:
        m.call(0x1EF4)
    elif op == 0x20:
        b[0x147C] = b[0xED]
    elif op == 0x7F:                                # picture upload: size in packets, LEDs and scan off
        m.w[0xD4] = b[D + 1] | b[D + 2] << 8 | b[D + 3] << 16
        m.w[0xD0], m.w[0xCC] = 0, 0x740000
        m.io(0xE000E180, 0x80000)
        for f in (0x13764, 0x13782, 0x60C0, 0x386C, 0x39B0):
            m.call(f)
        b[0x1DB], b[0x1D9] = 9, 14
    elif op >> 4 == 8:
        m.call(0x4380)
        m.ioset(0x40058000, 0xC0)
        n = m.w[0xD0] = idx << 8 | b[0x149A] | (op & 15) << 16
        m.w[0xCC] = n * 0x1C + 0x740000
        m.call(0x6F06, m.w[0xCC], 0x20000000 + D, 0x1C)
        m.ioset(0x4001C000, 0xC0)
        if n == 1:
            m.call(0x7B4A, 0, 0, 0, 0x87, 0xF0)
            m.call(0x1301A, 0x19, 0x5F, None, 0xFFFF, 0, 24, 0)
            m.call(0x1301A, 0x49, 0x79, 0x5CEC, 0xFFFF, 0, 24, 0)
        if m.w[0xD4]:
            m.call(0x1305E, 0x31, 0x79, (n * 100 & 0xFFFFFFFF) // m.w[0xD4] & 255, 2, 0xFFFF, 0, 24)
        if m.w[0xD4] == n + 1:
            m.call(0xDEEE)
            b[0xB0] = 3
            if b[0x1DB] == 9:
                m.call(0x10730)
            else:
                b[0x1D9] = 1
                m.call(0x10148)
            m.call(0x1368E)
    for k in range(0x1F):
        b[0x1498] += b[0x1479 + k]


# ------------------------------------------------------------ live bars
PWM = 0x179C, 0x18C2, 0x19E8
H = 0x7F
RAINBOW = [(H, 0, 0), (H, H, 0), (0, 255, 0), (0, H, H), (0, 0, 255), (H, 0, H)]
FLAT = {0: (0, 0, 0), 6: (255, 255, 255), 7: (255, 0, 0), 8: (255, H, 0), 9: (H, H, 0), 10: (0, 0, 255), 11: (0, 255, 0)}


@case(0x63C2, args=[lambda r: r.randrange(14), lambda r: r.randrange(15), lambda r: r.randrange(6)], setup=lambda m, r: [m.b.__setitem__(a, r.randrange(0xC0)) for a in (0x1A4, 0x1A5, 0x1A6)], trials=400)
def bar_led(m, style, col, height):
    led = m.f8(0x14B72 + 8 * col - height)          # height 0 = bottom row
    if style in FLAT:
        c = FLAT[style]
    elif style == 1:
        c = (255, 0, 0) if height < 2 else (H, H, 0) if height < 4 else (0, 255, 0)
    elif style in (2, 3):
        c = RAINBOW[height if style == 2 else 5 - height]
    elif style == 4:                                # moving diagonal hues
        c = [m.b[t + led] for t in (0x1DDD, 0x1E5B, 0x1ED9)]
    elif style == 5:                                # one cycling hue
        c = [m.f8(0x14E24 + m.b[a]) for a in (0x1A4, 0x1A5, 0x1A6)]
    else:
        return
    for t, v in zip(PWM, c):
        m.h[t + 2 * led] = v


def draw_bars(m):
    for col in range(15):
        for k in range(6):
            bar_led(m, m.b[0x14B9 if k < m.b[0x14BC + col] else 0x14BA], col, k)


HUES = 0x1D56, 0x1D83, 0x1DB0


@case(0x6334)
def bars_hue_start(m):
    for i in range(32):
        v = m.f8(0x14D01 + i)
        x = [(v + 0x40) % 0xC0 if v + 0x40 > 0xBF else v + 0x40, v - 0xC0 if v > 0xBF else v, v + 0x80 - 0xC0 if v + 0x80 > 0xBF else v + 0x80]
        diag_hue(m, i, x)


def diag_hue(m, i, x):
    for h, t, v in zip(HUES, (0x1DDD, 0x1E5B, 0x1ED9), x):
        m.b[h + i] = v
        for k in range(3):
            m.b[t + m.f8(0x14BE5 + 3 * i + k)] = m.f8(0x14E24 + v)


@case(0x6560, run=[0x63C2], trials=90, setup=lambda m, r: [m.b.__setitem__(0x1A7, r.choice([1, 2, 2, 3])), m.b.__setitem__(0xDE, r.choice([2, 2, 2, 1])), m.b.__setitem__(0xB2, r.choice([1, 1, 0])),
      [m.b.__setitem__(a, r.choice([0, 0xBF, r.randrange(0xC0)])) for a in [0x1A4, 0x1A5, 0x1A6] + [h + i for h in HUES for i in range(32)]], [m.b.__setitem__(0x149C + k, r.randrange(12)) for k in range(18)]])
def bars_tick(m):
    m.b[0x1A7] += 1
    if m.b[0x1A7] <= 2:
        return
    m.b[0x1A7] = 0
    if m.b[0xDE] != 2 or m.b[0xB2] == 0:
        return
    for a in (0x1A4, 0x1A5, 0x1A6):
        m.b[a] = 0 if m.b[a] + 1 > 0xBF else m.b[a] + 1
    for i in range(32):
        diag_hue(m, i, [m.b[h + i] - 1 if m.b[h + i] else 0xBF for h in HUES])
    for k in range(18):
        m.b[0x14B9 + k] = m.b[0x149C + k]
    draw_bars(m)


@case(0x6300, setup=lambda m, r: m.h.__setitem__(0x1A2, r.choice([0, 1, 2])))
def orphan_led_timer(m):
    m.h[0x1A2] -= 1
    if m.h[0x1A2] == 0:
        m.h[0x1A2], m.b[0x19A] = m.h[0x1A0], 1


@case(0x6284, setup=lambda m, r: (m.b.__setitem__(0xAC, r.choice([0, 1])), m.b.__setitem__(0xDE, r.choice([0, 1]))))
def orphan_led_out(m): m.h[0x1874] = 0 if m.b[0xAC] and m.b[0xDE] == 0 else m.b[0x19F]


@case(0x62A4)
def orphan_led_nothing(m): pass


@case(0x62A6, setup=lambda m, r: m.b.__setitem__(0x19E, r.choice([0, 0x7E, 0x7F])))
def orphan_led_breathe(m):
    m.b[0x19F] = m.f8(0x14DA2 + m.b[0x19E])
    m.b[0x19E] = 0 if m.b[0x19E] + 1 > 0x7F else m.b[0x19E] + 1


@case(0x62C4)
def orphan_led_on(m): m.b[0x19F] = 0xFF


@case(0x62CC, setup=lambda m, r: (m.b.__setitem__(0x19A, r.choice([0, 1, 1, 1])), m.b.__setitem__(0x19B, r.randrange(4))))
def orphan_led_task(m):
    if m.b[0x19A]:
        m.b[0x19A] = 0
        if m.b[0x19B] < 3:
            m.call((0x62C4, 0x62A6, 0x62A4)[m.b[0x19B]])
        m.call(0x6284)


# ------------------------------------------------------------ LED matrix scan
GATES = [(P0, 11), (P0, 8), (P3, 9), (P3, 12), (P3, 17), (P2, 11), None,        # red, rows of 21
         (P1, 5), (P3, 8), (P3, 11), (P3, 16), (P2, 10), (P2, 13), None,        # green
         (P1, 4), (P0, 9), (P3, 10), (P3, 13), (P3, 18), (P2, 12), None]        # blue
T0, T1, T2, T3, T5 = 0x40000000, 0x40002000, 0x40004000, 0x40006000, 0x4000A000
DUTY = [T1 + 0x30, T1 + 0x34, T1 + 0x40, T2 + 0x24, T2 + 0x28, T2 + 0x2C, T1 + 0x38, T1 + 0x3C, T1 + 0x44, T2 + 0x20, T0 + 0x20, T1 + 0x48,
        T0 + 0x2C, T0 + 0x28, T0 + 0x24]            # timer compare register of each of the 15 columns


def dark_pwm(m, r):
    m.b[0x17D] = r.randrange(23)
    if r.random() < .4:
        for k in range(0x93 * 3):
            m.h[0x179C + 2 * k] = 0


@case(0x5E08, setup=dark_pwm, trials=400)
def row_on(m):
    s = m.b[0x17D]
    if s < 21 and GATES[s] and any(m.h[PWM[s // 7] + 2 * k] for k in range(s % 7 * 21, s % 7 * 21 + 21)):
        hi(m, *GATES[s])


@case(0x5D04, args=[0x20000000], setup=dark_pwm, trials=100)
def row_duty(m, r0):
    s = m.b[0x17D]
    base = PWM[s // 7] + 42 * (s % 7) if s < 21 else 0
    for k, reg in enumerate(DUTY):
        m.io(reg, 0x5A000000 + m.h[base + 2 * k])


@case(0x60C0)
def rows_off(m):
    for p, v in ((P0, 0xB00), (P1, 0x30), (P2, 0x3C00), (P3, 0x73F00)):
        m.ioset(p + 0x28, v)


@case(0x611C, io={T3 + 0xA8: lambda k, s: dice(s, k) & 1}, setup=lambda m, r: (m.b.__setitem__(0x42, r.choice([0, 0, 1])), m.b.__setitem__(0x145, r.choice([0, 1, 1])), m.b.__setitem__(0x17E, r.randrange(16)), m.b.__setitem__(0x17D, r.choice([0, 19, 20]))), trials=120)
def scan_irq(m):
    """row timer: one LED row and, in the dark gap before it, one key column"""
    if m.io(T3 + 0xA8) & 1:
        m.io(T3 + 4, 0)
        m.io(T3, 0)
        m.call(0x60C0)
        for t in (T1, T0, T2, T5):
            m.io(t, 0)
        m.call(0x1364C)
        for t in (T0, T1, T2, T5):
            m.io(t + 4, 0)
        m.call(0x13764)
        m.call(0x393C)
        if m.b[0x42] == 0 and m.b[0x145]:           # no key scan while the boot sweep runs
            m.b[0x1353 + m.b[0x17E]] = m.call(0x388E)
            m.b[0x17E] += 1
            if m.b[0x17E] > 14:
                m.b[0x17E], m.b[0x42] = 0, 1
        for f in (0x13614, 0x5D04, 0x5E08):
            m.call(f)
        for t in (T0, T1, T2, T5, T3):
            m.ioset(t, 1)
    m.io(T3 + 0xAC, 1)
    m.b[0x17D] += 1
    if m.b[0x17D] > 20:
        m.b[0x17D] = 0


@case(0x61E4)
def scan_keys_now(m):
    for k in range(15):
        m.b[0x17E] = k
        m.b[0x1353 + k] = m.call(0x388E)
    m.b[0x17E], m.b[0x42] = 15, 1


@case(0x66D0)
@case(0x66F0)
@case(0x66F2)
@case(0x6730)
def ws_wait(m): pass


@case(0x6750, run=[0x66D0, 0x66F0, 0x66F2, 0x6730])
def ws2812_send(m):
    """30 bytes, most significant bit first, on P0.2; ones and zeros differ only in the pulse width"""
    for k in range(240):
        m.ioset(P0 + 0x24, 4)
        m.ioset(P0 + 0x28, 4)


@case(0x6BF4)
def second_light_off(m):
    zero(m, 0x1F57, 30)
    m.call(0x6750)


@case(0x5BBC, args=[lambda r: r.randrange(5)], setup=lambda m, r: (m.w.__setitem__(0xD0, r.choice([1, 1, 2, 77])), m.w.__setitem__(0xD4, r.choice([0, 100, 300]))), trials=120)
def loading_screen(m, style):
    """no caller: four layouts of "LOADING nn%" """
    if m.w[0xD0] == 1:
        m.call(0x7B4A, 0, 0, 0, 0x87, 0xF0)
        if style == 0:
            m.call(0x1301A, 0x18, 0x2E, None, 0xFFFF, 0, 24, 0)
            m.call(0x1301A, 0x48, 0x46, 0x5CEC, 0xFFFF, 0, 24, 0)
        elif style < 4:
            m.call(0x1301A, *((0x23, 0x1E), (0x28, 0x2D), (0x32, 0x37))[style - 1], None, 0xFFFF, 0, 24 if style == 3 else 16, 0)
    if m.w[0xD4] and style < 4:
        m.call(0x1305E, *((0x2A, 0x46), (0x62, 0x1E), (0x60, 0x2D), (0x92, 0x37))[style], m.w[0xD0] * 100 // m.w[0xD4], 2, 0xFFFF, 0, 24 if style in (0, 3) else 16)


# ------------------------------------------------------------ UART0
@case(0x13B76)
def uart_on(m): m.io(0x40054004, 0x317)


@case(0x13B7E)
def uart_init(m):
    B = 0x40054000
    m.ioset(0x4005E000, 0x40000)
    for o, v in ((0xC, 0x83), (0x28, 0), (4, 0), (0, 0x1A)):
        m.io(B + o, v)
    m.ioclr(B + 0xC, 0x80)
    m.io(B + 8, 7)
    m.call(0x13B76)
    m.io(B + 0x30, 0xC1)
    m.io(0xE000E100, 0x100)


@case(0x13BBA, setup=lambda m, r: m.b.__setitem__(0x25F, r.choice([0, 1, 2])))
def frame_gap(m):
    """2 ms without a byte ends a received frame"""
    if m.b[0x25F]:
        m.b[0x25F] -= 1
        if m.b[0x25F] == 0:
            m.b[0x25E] = 1


@case(0x13BDE, io={0x40054014: lambda k, s: 0x20 if k > 2 else 0})
def uart_first_byte(m):
    m.io(0x40054000, m.b[0x260E])
    while not m.io(0x40054014) & 0x20:
        pass


UART = 0x40054000


@case(0x13ACC, setup=lambda m, r: (m.b.__setitem__(0x25B, r.randrange(34)), m.b.__setitem__(0x25C, r.randrange(4)), m.b.__setitem__(0x25D, r.randrange(6))),
      io={UART + 8: lambda k, s: (dice(s, k) % 8 << 1 | (k > dice(s, 'n') % 4) | dice(s, 'e') % 4 << 8), UART + 0x14: lambda k, s: dice(s, k, 's') & 255}, trials=400)
def uart_irq(m):
    v = m.io(UART + 8)
    while not v & 1:
        kind = v >> 1 & 7
        if kind == 1:
            if m.io(UART + 0x14) & 0x20:
                m.b[0x25C] += 1
                if m.b[0x25C] < m.b[0x25D]:
                    m.io(UART, m.b[0x260E + m.b[0x25C]])
        elif kind == 2:
            s = m.io(UART + 0x14)
            m.b[0x25A] = 1
            if s & 1:
                m.b[0x25EC + m.b[0x25B]] = m.io(UART)     # no limit on the count here
                m.b[0x25B] += 1
            m.b[0x25F] = 2
        elif kind == 3:
            m.io(UART + 0x14)
        elif kind == 7:
            if m.io(UART + 0x14) & 0x40:
                m.b[0xF4] = 2
        v = m.io(UART + 8)
    if v & 0x100:
        m.ioset(UART + 0x20, 0x100)
    elif v & 0x200:
        m.ioset(UART + 0x20, 0x200)


# ------------------------------------------------------------ nRF24 driver, never called
XFER, WREG, RREG, SEND, PWR = 0x4B98, 0x4BD8, 0x4BFA, 0x4C7E, 0x4C56


@case(0x4B98, args=[U8], io={P1: lambda k, s: 0x200 if dice(s, k) & 1 else 0}, ret=8)
def nrf_byte(m, v):
    for _ in range(8):
        (hi if v & 0x80 else lo)(m, P3, 6)
        hi(m, P3, 5)
        v = v << 1 & 255 | m.io(P1) >> 9 & 1
        lo(m, P3, 5)
    return v


@case(0x4BD8, args=[U8, U8])
def nrf_write(m, r, v): lo(m, P0, 14), m.call(XFER, r), m.call(XFER, v), hi(m, P0, 14)


@case(0x4BFA, args=[U8], ret=8)
def nrf_read(m, r):
    lo(m, P0, 14)
    m.call(XFER, r)
    v = m.call(XFER, 0)
    hi(m, P0, 14)
    return v


@case(0x4C1A)
def nrf_receive_mode(m):
    m.call(WREG, 0xE2, 0)
    m.call(WREG, 0x27, m.call(RREG, 7))
    lo(m, P0, 15)
    m.call(WREG, 0x20, m.call(RREG, 0) | 1)
    hi(m, P0, 15)


@case(0x4C56, args=[lambda r: r.randrange(2)], stubret={RREG: lambda r, m: r & 255})
def nrf_bank(m, k):
    if (m.call(RREG, 7) >= 0x80) == (k == 0):
        m.call(WREG, 0x50, 0x53)


@case(0x4C7E, args=[U8, 0x20001000, lambda r: r.randrange(40)])
def nrf_write_block(m, r, p, n):
    lo(m, P0, 14)
    m.call(XFER, r)
    for k in range(n):
        m.call(XFER, m.rd(p + k))
    hi(m, P0, 14)


@case(0x4DCC, args=[U8, lambda r: r.randrange(40)], stubret={XFER: lambda r, m: r & 255})
def nrf_read_block(m, r, n):
    lo(m, P0, 14)
    m.call(XFER, r)
    for k in range(min(n, 34)):
        m.b[0x1459 + k] = m.call(XFER, 0)
    hi(m, P0, 14)


@case(0x4E00, args=[lambda r: r.randrange(3)], stubret={RREG: lambda r, m: r & 255})
def nrf_power(m, on):
    v = m.call(RREG, 0)
    m.call(WREG, 0x20, v | 2 if on == 1 else v & 0xFD)


BLK = dict(ins={SEND: (1, lambda a: a[2])})


@case(0x4CB0, args=[U8, lambda r: r.getrandbits(32)], **BLK)
def nrf_bank1_word(m, r, v):
    m.call(PWR, 1)
    m.call(SEND, r, v.to_bytes(4, 'big'), 4)
    m.call(PWR, 0)


@case(0x4CE6, args=[lambda r: r.randrange(7)])
def nrf_tx_power(m, k):
    k = min(k, 5)
    m.call(0x4CB0, 0x24, {2: 0xD196821B, 5: 0xF996821B}.get(k, 0xC196821B))
    m.call(WREG, 0x26, (1, 3, 3, 5, 7, 7)[k])


NVR = 0x1FFF0C00


@case(0x4D62, **BLK)
def nrf_address(m):
    a = m.rd(NVR)
    b = m.rd(NVR + 1)
    for k, v in enumerate((0xA6, a, 0x53, b, 0xE9)):
        m.b[0x12C + k] = v
    m.b[0x11D] = a & 3
    adr = bytes(m.b[0x12C + k] for k in range(5))
    m.call(SEND, 0x2A, adr, 5)
    m.call(SEND, 0x30, adr, 5)
    m.call(WREG, 0x25, m.f8(0x148D4 + m.b[0x11D]))
    m.call(WREG, 0x22, 1)
    m.call(0x4CE6, 0 if a == b == 0 else 5)


@case(0x4E20, stubret={RREG: lambda r, m: r & 1}, **BLK)
def nrf_init(m):
    for port, pin, f in ((P3, 6, hi), (P3, 5, lo), (P0, 14, hi), (P0, 15, lo)):
        out(m, port, pin)
        f(m, port, pin)
    m.call(0x7FA4, 20)
    m.call(0x4E00, 1)
    m.call(0x7FA4, 100)
    m.call(PWR, 0)

    def pair(k): m.call(WREG, m.f8(0x148F8 + 2 * k) | 0x20, m.f8(0x148F9 + 2 * k))
    for k in range(20, -1, -1):
        pair(k)
    if m.call(RREG, 0x1D) == 0:
        m.call(WREG, 0x50, 0x73)
    pair(22), pair(21)
    m.call(PWR, 1)
    for r in (4, 5):
        m.call(SEND, r | 0x20, m.rd(0x148D8 + 4 * r, 4).to_bytes(4, 'little'), 4)
    m.call(0x4DCC, 8, 4)
    for k in (6, 7):
        m.call(SEND, k + 6 | 0x20, m.rd(0x148D8 + 4 * k, 4).to_bytes(4, 'big'), 4)
    m.call(SEND, 0x24, b'\xff\x96\x82\x1b', 4)
    m.call(0x7FD6, 300)
    m.call(SEND, 0x24, b'\xf9\x96\x82\x1b', 4)
    m.call(SEND, 0x2E, bytes(m.b[0x136 + k] for k in range(11)), 11)
    m.call(PWR, 0)
    m.call(0x4D62)
    m.call(0x4C1A)


def hop(m):
    m.b[0x11D] = 0 if m.b[0x11D] + 1 > 3 else m.b[0x11D] + 1
    m.call(WREG, 0x25, m.f8(0x148D4 + m.b[0x11D]))


@case(0x4FC0, setup=lambda m, r: m.b.__setitem__(0x11D, r.randrange(5)))
def nrf_hop(m): hop(m)


@case(0x4FE2)
def nrf_clear(m):
    m.call(WREG, 0xE2, 0), m.call(WREG, 0xE1, 0), m.call(WREG, 0x27, m.call(RREG, 7)), lo(m, P0, 15)


@case(0x5010, args=[U8, 0x20001439, U8])
def nrf_load(m, r, p, n):
    if not m.call(RREG, 0x17) & 0x20:
        m.call(SEND, r, p, n)


@case(0x502E, stubret={RREG: lambda r, m: r & 255})
def nrf_send_mode(m):
    m.call(WREG, 0xE1, 0)
    lo(m, P0, 15)
    m.call(WREG, 0x20, m.call(RREG, 0) & 0xFE)
    hi(m, P0, 15)


@case(0x505C, stubret={RREG: lambda r, m: 0 if r % 2 else r >> 8 & 255}, setup=lambda m, r: (m.b.__setitem__(0xE0, r.choice([0, 1])), m.b.__setitem__(0x1459, 3), m.b.__setitem__(0x145A, r.choice([0xB1, 0xB1, 0]))), ret=8, trials=300)
def nrf_send(m):
    b = m.b
    m.call(WREG, 0xE1, 0), m.call(WREG, 0xE2, 0), m.call(0x502E)
    m.call(0x5010, 0xA0, 0x20001439, b[0x1439])
    for k in range(10):
        m.call(0x7FD6, 100)
        s = m.call(RREG, 7)
        if k == 9:
            m.call(0x4E20)
            return 0x10
        if s & 0x30:
            break
    lo(m, P0, 15)
    m.call(WREG, 0x27, 0x30)
    if s & 0x20:
        b[0x11E] = b[0x11C] = 0
        b[0x118] = s >> 1 & 7
        b[0x117] = m.call(RREG, 0x60)
        m.call(0x4DCC, 0x61, b[0x117])
        if b[0xE0] == 0 and b[0x118] == 0 and b[0x1459] == 3 and b[0x145A] == 0xB1:
            b[0x12EC] = b[0x145B]
    m.call(0x4FE2)
    return s


@case(0x5102, stubret={0x505C: lambda r, m: 0x10 if r & 1 else 0x20}, setup=lambda m, r: (m.b.__setitem__(0x124, r.choice([0, 1])), m.b.__setitem__(0x114, r.choice([0, 1])), m.b.__setitem__(0x121, r.choice([0, 1, 5]))))
def nrf_report(m):
    b = m.b
    if not m.call(0x505C) & 0x10:
        b[0x11A if b[0x124] else 0x119] = 0
        b[0x114] = b[0x121] = 0
        m.h[0x126] = 8
        return
    m.h[0x126], b[0x11E] = 1, 0
    m.call(0x4FC0)
    if b[0x114]:
        if b[0x121]:
            b[0x121] -= 1
            if b[0x121] == 0:
                b[0x114] = 0
    else:
        b[0x121] = 0


@case(0x5150)
def nrf_buffer_clear(m): zero(m, 0x1439, 32)


@case(0x5162, stubret={RREG: lambda r, m: 0 if r % 3 else 0x20})
def nrf_send_no_ack(m):
    m.call(WREG, 0xE1, 0), m.call(WREG, 0xE2, 0), m.call(0x502E)
    m.call(0x5010, 0xB0, 0x20001439, m.b[0x1439])
    while True:
        m.call(0x7FD6, 50)
        if m.call(RREG, 7) & 0x30:
            break
    lo(m, P0, 15)
    m.call(WREG, 0x27, 0x30)
    m.call(0x4C1A)


EAE4 = dict(ins={0x1EAE: (1, 4)})


@case(0x51B0, args=[0, 0, 0, 0], **EAE4)
def nrf_save_address(m, *a): m.call(0x1EAE, NVR, bytes((m.b[0x111], m.b[0x112], 0, 0)), 0, 4)


@case(0x5606, args=[0, 0, 0, 0], **EAE4)
def nrf_forget_address(m, *a):
    m.b[0x111] = m.b[0x112] = 0
    m.call(0x1EAE, NVR, bytes(4), 0, 4)


def nrf_setup(m, r):
    b = m.b
    b[0x115], b[0x11B] = r.choice([0, 0, 0, 1]), r.choice([1, 1, 1, 0])
    b[0xE0], b[0x113] = r.choice([0, 0, 1]), r.choice([0, 1])
    for a in (0x58, 0x5C, 0x5A, 0x5B, 0x114, 0x9B, 0x49):
        b[a] = r.choice([0, 0, 1])
    b[0x1459], b[0x145A] = 4, r.choice([0xA1, 0xA1, 0])


@case(0x51CC, run=[0x5150], setup=nrf_setup, stubret={RREG: lambda r, m: (0x40, 0xFF, 0, 0)[r & 3]}, trials=600)
def nrf_task(m):
    b, T = m.b, 0x1439
    if b[0x115] or not b[0x11B]:
        return
    b[0x11B] = 0
    s = m.call(RREG, 7)
    if s & 0x40 and s != 0xFF:
        b[0x118] = s >> 1 & 7
        m.call(WREG, 0x27, s)
        b[0x117] = m.call(RREG, 0x60)
        m.call(0x4DCC, 0x61, b[0x117])
        if b[0x1459] == 4 and b[0x145A] == 0xA1:
            b[0x111], b[0x112] = b[0x145B], b[0x145C]
            m.call(0x51B0)
            m.call(0x4D62)
            b[0xE0] = 0
        m.call(0x4FE2)
        return

    def packet(*d, send=0x5102):
        zero(m, T, 32)
        for k, v in enumerate(d):
            b[T + k] = v
        m.call(send)
    if b[0xE0]:
        if b[0x113]:
            for a in (0x58, 0x5C, 0x5A, 0x5B, 0x113):
                b[a] = 0
            packet(3, 0x51, 0x4A, send=0x5162)
    elif b[0x58]:
        b[0x114] = b[0x121] = b[0x58] = 0
        b[0x110] += 1
        if b[0x49] == 0:
            b[0x119], b[0x122] = 1, 30
        b[0x124] = 0
        packet(11, b[0x110], 0xA1, *[b[0x99 + k] for k in range(8)])
    elif b[0x5C]:
        b[0x120] = b[0x114] = b[0x121] = b[0x5C] = 0
        b[0x110] += 1
        if b[0x49] == 0:
            b[0x11A], b[0x123] = 1, 30
        b[0x124] = 1
        packet(18, b[0x110], 0xA2, *[b[0x1381 + k] for k in range(15)])
    elif b[0x5A]:
        b[0x110] += 1
        b[0x5A] = 0
        packet(5, b[0x110], 0xA3, b[0x75], b[0x76])
    elif b[0x5B]:
        b[0x110] += 1
        b[0x5B] = 0
        packet(4, b[0x110], 0xA4, b[0x71])
    elif b[0x114] and b[0x9B] == 0:
        packet(3, 0xA6, 0x58)


@case(0x54E4, stubret={0x505C: lambda r, m: 0x10 if r & 1 else 0x20}, setup=lambda m, r: m.b.__setitem__(0x11E, r.choice([0, 16, 17])))
def nrf_resend(m):
    if m.call(0x505C) & 0x10 and m.b[0x11E] < 17:
        m.h[0x126] = 1
        m.b[0x11E] += 1
        m.call(0x4FC0)
    else:
        m.b[0x11E], m.h[0x126] = 0, 8


@case(0x550E, setup=lambda m, r: (m.b.__setitem__(0xE0, r.choice([0, 0, 1])), m.b.__setitem__(0x120, r.choice([0, 98, 99]))))
def nrf_idle_timer(m):
    if m.b[0xE0] == 0:
        m.b[0x120] += 1
        if m.b[0x120] > 99:
            m.b[0x120], m.b[0x114], m.b[0x121] = 0, 1, 8


@case(0x5532, setup=lambda m, r: (m.b.__setitem__(0xE0, r.choice([0, 1, 1])), m.b.__setitem__(0x11F, r.choice([0, 3, 4]))))
def nrf_pair_timer(m):
    if m.b[0xE0]:
        m.b[0x11F] += 1
        if m.b[0x11F] > 4:
            m.b[0x11F], m.b[0x113] = 0, 1


@case(0x5552, **BLK)
def nrf_pair_address(m):
    adr = bytes((0x15, 0x59, 0x2A, 0xC6, 0x39))
    for k, v in enumerate(adr):
        m.b[0x131 + k] = v
    m.call(SEND, 0x2B, adr, 5), m.call(SEND, 0x30, adr, 5)
    m.call(WREG, 0x25, 0x51), m.call(WREG, 0x22, 2), m.call(0x4CE6, 0)


@case(0x559A)
def nrf_pair(m): m.call(0x5552), m.call(0x4C1A)


@case(0x55A6, args=[U8], ins={SEND: (1, 4)})
def nrf_carrier(m, ch):
    m.call(PWR, 1)
    m.call(SEND, 0x24, bytes(m.b[0x128 + k] for k in range(4)), 4)
    m.call(PWR, 0)
    m.call(WREG, 0x25, 0x25)                        # the channel argument is lost
    for k in range(4):
        m.b[0x1439 + k] = k
    m.call(WREG, 0xE1, 0)
    m.call(0x5010, 0xA0, 0x20001439, 4)
    m.call(0x502E)
    m.b[0x115] = 1
