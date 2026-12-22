"""Models of the key-light engine (0xB000-0xE068). See difftest.py.

State: [0x145] running animation, [0x149] phase, [0x159] direction, [0x144]
colour (0-7 palette, 8 rainbow, 0xFF custom), [0x140F] custom-rainbow flag,
[0x1409..B] custom colour, [0x16C] step time base, [0x148] "recompute step time",
[0x151] per-LED fade flag. Per LED (126): R/G/B tables and a level byte.
"""
from difftest import case

R, G, B, LV, N = 0x1B0E, 0x1B8C, 0x1C0A, 0x1C88, 0x7E
PAL, PAL2 = 0x1493E, 0x14FE1        # 8 fixed colours; 107 mixed colours
COLS, DIAG, RING = 0x14B6D, 0x14BE5, 0x14A0F    # 15x8 (6 used), 32x3, 9x12 LED numbers
WHEEL, WAVE, DECAY = 0x14E24, 0x14C46, 0x14DA2  # 192 hue, 96 breathing, 128 decay
PR, PG, PB = 0x150F, 0x153C, 0x1569             # hue phases, forward
QR, QG, QB = 0x1596, 0x15A5, 0x15B4             # hue phases, backward
WP, WP2 = 0x14D3, 0x1500                        # wave phases
RND = 0xBB06
COLOUR = lambda m, r: m.b.__setitem__(0x144, r.choice([0, 3, 7, 8, 9, 0xFF]))  # noqa: E731


def setup(m, r):
    COLOUR(m, r)
    m.b[0x140F] = r.choice([0, 1, 2])
    m.b[0x159] = r.choice([0, 0, 1, 5])
    if r.random() < .5:
        m.b[0x145] = r.randrange(0x1F)


def pal(m, led, c, table=PAL):
    for t, k in ((R, 0), (G, 1), (B, 2)):
        m.b[t + led] = m.f8(table + 3 * c + k)


def fill(m, base, v, n=N):
    for i in range(n):
        m.b[base + i] = v


def grid(m, table, stride, i, k):
    return m.f8(table + stride * i + k)


def custom(m, n=N):
    for i in range(n):
        for t, k in ((R, 0x1409), (G, 0x140A), (B, 0x140B)):
            m.b[t + i] = m.b[k]


def paint(m):
    """whole board in the chosen fixed or custom colour; False if neither applies"""
    c = m.b[0x144]
    if c < 8:
        for i in range(N):
            pal(m, i, c)
    elif c == 0xFF and m.b[0x140F] == 0:
        custom(m)
    else:
        return False
    return True


def start(m, anim, base, **kw):
    fill(m, LV, 0)
    m.h[0x16C] = base
    m.b[0x148] = 1
    m.b[0x145] = anim
    for k, v in kw.items():
        m.b[int(k[1:], 16)] = v


def step(m, a, top, fwd):
    """advance a phase byte with wrap at top"""
    v = m.b[a]
    if fwd:
        v = (v + 1) & 0xFF
        m.b[a] = 0 if v > top else v
    else:
        m.b[a] = top if v == 0 else v - 1


def sparkle(m):
    return m.b[0x144] == 8 or (m.b[0x144] == 0xFF and m.b[0x140F] == 1)


# ------------------------------------------------------------ small helpers
@case(0xB000, setup=setup)
def level_from_table(m):
    m.b[0x156] = m.f8((0x151B8 if m.b[0x144] == 0xFF else 0x151B0) + m.b[0x155])


@case(0xB01C, args=[lambda r: r.randrange(N), lambda r: r.randrange(8)])
def set_led_palette(m, led, c):
    pal(m, led, c)


@case(0xB03A)
def clear_levels(m):
    fill(m, LV, 0)


@case(0xB04C, run=[0xB03A, 0xB01C])
def demo_start(m):
    start(m, 0, 300, _14a=0, _14b=0, _151=1, _149=0)
    for i in range(N):
        pal(m, i, (i + 2) & 7)


@case(0xB118, run=[], setup=lambda m, r: (COLOUR(m, r), m.b.__setitem__(0x157, r.randrange(8))))
def step_time(m):
    if m.b[0x148]:
        m.b[0x148] = 0
        s = m.f8((0x151D1 if m.b[0x144] == 0xFF else 0x151C9) + m.b[0x157])
        m.b[0x158] = s
        m.h[0x16E] = s * m.h[0x16C] // 400
        m.h[0x170] = m.h[0x16E]


@case(0xB152, args=[lambda r: r.randrange(0x93)] + [lambda r: r.randrange(65536)] * 3)
def set_pwm(m, i, r, g, b):
    m.h[0x179C + 2 * i], m.h[0x18C2 + 2 * i], m.h[0x19E8 + 2 * i] = r, g, b


def blink(m, bit, colour):
    return colour if m.w[0x174] >> bit & 1 else (0, 0, 0)


def out_setup(m, r):
    for a, c in ((0xAC, [0, 0, 0, 1]), (0xDE, [0, 1, 2]), (0xB8, [0, 0, 0, 1]), (0x15F, [0, 0, 1]),
                 (0xE0, [0, 1]), (0xE1, [0, 1]), (0xDF, [1, 2, 4]), (0xB7, [0, 1]), (0xD8, [0, 1]),
                 (0xB2, [0, 0, 1]), (0x163, [0, 0, 1])):
        m.b[a] = r.choice(c)
    m.b[0x15E] = r.randrange(8)


@case(0xB164, run=[0xB152], setup=out_setup, trials=200)
def compose_pwm(m):
    """level * brightness * colour >> 16 for the 83 fitted LEDs, with the indicators on top"""
    def put(i, rgb):
        set_pwm(m, i, *rgb)
    if m.b[0xAC] and m.b[0xDE] == 0:
        for i in range(0x93):
            put(i, (0, 0, 0))
        return
    if m.b[0xB8]:
        for i in range(N):
            put(i, (0, 0, 0))
        return
    f, wireless = m.w[0x174], m.b[0xE0] or m.b[0xE1]
    for k in range(0x53):
        i = m.f8(0x149BC + k)
        if m.b[0x15F]:                              # limit reached: whole board blinks
            c = m.b[0x15E]
            put(i, [m.f8(PAL + 3 * c + j) for j in range(3)] if f >> 5 & 1 else (0, 0, 0))
            continue
        de, df = m.b[0xDE], m.b[0xDF]
        if i == 0x2E and wireless and de == 2:
            put(i, blink(m, 4, (0, 0xFF, 0)))
        elif i == 0x2B and wireless and de == 1 and df == 1:
            put(i, blink(m, 4, (0, 0, 0xFF)))
        elif i == 0x2C and wireless and de == 1 and df == 2:
            put(i, blink(m, 4, (0, 0xFF, 0xFF)))
        elif i == 0x2D and wireless and de == 1 and df == 4:
            put(i, blink(m, 4, (0xA0, 0x20, 0xF0)))
        elif i == 0x3F and f >> 1 & 1:
            put(i, (0xFF, 0xFF, 0xFF))
        elif i == 0x6A and f >> 3 & 1:
            put(i, (0xFF, 0xFF, 0xFF))
        elif i == 0x73 and m.b[0xB7] and m.b[0xD8]:
            put(i, blink(m, 7, (0xFF, 0, 0)))
        elif m.b[0xB2] == 0:
            lv = m.b[LV + i]
            if lv == 0 or m.b[0x163]:
                put(i, (0, 0, 0))
            else:
                put(i, [m.b[0x156] * lv * m.b[t + i] >> 16 for t in (R, G, B)])


@case(0xB3D0)
def locks_on(m):
    m.w[0x174] |= 0xF


@case(0xB45C)
def locks_off(m):
    m.w[0x174] &= ~0xF


def ind_setup(m, r):
    for a, c in ((0x153, [0, 0, 1]), (0x60, [0, 0, 1, 2]), (0x152, [0, 0, 1]), (0x15F, [0, 0, 1]),
                 (0xE0, [0, 1]), (0xE1, [0, 1]), (0xE2, [0, 1]), (0xB7, [0, 1]), (0xD8, [0, 1]), (0x4C, [0, 1, 2, 3]),
                 (0x154, [0, 5, 6, 7, 255]), (0xF0, [0, 0x2F, 0x30, 0x31])):
        m.b[a] = r.choice(c)
    for a in (0x168, 0xF6, 0xF8, 0x16A):
        m.h[a] = r.choice([0, 0, 5])
    if r.random() < .5:
        m.w[0x178] = m.w[0x174] ^ r.randrange(16)


@case(0xB468, run=[0xB3D0, 0xB45C], setup=ind_setup, trials=300)
def indicators(m):
    F = 0x174

    def flag(bit, on):
        m.w[F] = m.w[F] | 1 << bit if on else m.w[F] & ~(1 << bit)
    if m.b[0x153] == 1 or m.b[0x60] == 1 or m.b[0x152] == 1:
        if m.h[0x168] == 0:
            m.h[0x168] = 180
            m.b[0x154] += 1
            m.w[F] = m.w[F] & ~0xF if m.b[0x154] & 1 else m.w[F] | 0xF
            if m.b[0x152] == 1 and m.b[0x154] > 6:
                m.b[0x152] = 0
    elif m.b[0x15F] == 0:
        host = m.b[0x12EC]
        winlock = m.b[0x4F] >> m.b[0x4C] & 1
        m.w[F] = m.w[F] & ~0xF | host & 7 | winlock << 3
        ch = m.w[0x178] ^ m.w[F]
        if ch & 0xF:
            for bit, ev in ((0, 1), (1, 2), (3, 3)):
                if ch >> bit & 1:
                    m.call(0x10764, ev)
            m.w[0x178] = m.w[F]
    elif m.h[0x168] == 0:
        m.h[0x168] = 180
        m.b[0x154] += 1
        flag(5, m.b[0x154] & 1)
        if m.b[0x154] > 6:
            flag(5, 0)
            m.b[0x15F] = 0
    if m.b[0xE0]:                                   # pairing: fast blink
        if m.h[0xF6] == 0:
            m.h[0xF6] = 100
            m.w[F] ^= 0x10
    elif m.b[0xE1] and m.h[0xF6] == 0:              # connecting: 48 half periods of 250 ms
        m.h[0xF6] = 250
        m.b[0xF0] += 1
        flag(4, m.b[0xF0] & 1)
        if m.b[0xF0] > 0x30:
            flag(4, 0)
            m.b[0xE1] = 0
    if m.b[0xE2] and m.h[0xF8] == 0:
        m.h[0xF8] = 200
        m.b[0x10F] += 1
        flag(6, m.b[0x10F] & 1)
    if m.b[0xB7] and m.b[0xD8] and m.h[0x16A] == 0:
        m.h[0x16A] = 180
        m.w[F] ^= 0x80


@case(0xB60E, run=[0xB01C, 0xB3D0, 0xB45C], setup=lambda m, r: m.b.__setitem__(0x14B, r.choice([0, 1, 2, 3, 9, 255])))
def led_test_cycle(m):
    """white? test colours 0/3/5/7 in turn, lock LEDs on for 3 and 7"""
    k = (m.b[0x14B] + 1) & 0xFF
    k = 0 if k > 3 else k
    m.b[0x14B] = m.b[0x14A] = k
    for i in range(N):
        pal(m, i, (0, 3, 5, 7)[k])
    m.w[0x174] = m.w[0x174] | 0xF if k & 1 else m.w[0x174] & ~0xF


@case(0xB6A2)
def save_settings_keep_flash(m):
    b = [0xA5] + [m.f8(0x8000 + k) for k in range(1, 0x11)]
    b[0xA], b[0xB] = m.b[0xDE], m.b[0xDF]
    for k, v in enumerate(b):
        m.b[0x1788 + k] = v
    m.call(0x1EAE, 0x8000, 0x20001788, 0, 0x14)


@case(0xDEEE)
def save_settings(m):
    src = [None, 0x146, 0x144, 0x15A, 0x155, 0x157, 0x188, 0x189, 0x18C, 0x18A, 0xDE, 0xDF, 0x4C, 0x1DB, 0x4F, 0x1DA, 0x4D]
    for k, a in enumerate(src):
        m.b[0x1788 + k] = m.b[a] if a else 0xA5
    m.call(0x1EAE, 0x8000, 0x20001788, 0, 0x14)


@case(0xDFC6)
def save_live_colour(m):
    for k, a in enumerate((0x140C, 0x140D, 0x140E, 0x1413, 0x1414, 0x1415, 0x1416)):
        m.b[0x1788 + k] = m.b[a]
    m.call(0x1EAE, 0x8000, 0x20001788, 0x30)


@case(0xB6FC, run=[0xB03A], setup=lambda m, r: m.b.__setitem__(0x14A, r.choice([0, 1, 8, 9, 10, 0x7F, 0xFF])))
def reset_blink(m):
    k = m.b[0x14A]
    fill(m, LV, 0 if k & 1 else 0xFF)
    m.b[0x14A] = k + 1
    k = (k + 1) & 0xFF
    if 9 < k < 0x80:
        fill(m, LV, 0)
        link = m.b[0xDE], m.b[0xDF]
        m.call(0x1DC0)
        m.call(0x7AA4)
        m.b[0xDE], m.b[0xDF] = link
        for f in (0xB6A2, 0xB086, 0xE3D6, 0xF054):
            m.call(f)
    m.call(0x4380)


@case(0xB760, run=[0xB03A])
def dark(m):
    fill(m, LV, 0)


# ------------------------------------------------------------ animation steps
@case(0xB768)
@case(0xC522)
def ripple_fade_out(m):
    for i in range(N):
        v = m.b[0x170A + i]
        if v not in (0, 0x3F):
            m.b[0x170A + i] = v - 1
            m.b[LV + i] = m.f8(DECAY + v - 1)


@case(0xBC8C)
def ripple_fade_in(m):
    for i in range(N):
        v = m.b[0x170A + i]
        if v not in (0, 0x3F):
            m.b[0x170A + i] = v + 1
            m.b[LV + i] = m.f8(DECAY + (v + 1 & 0xFF))


def hue(m, led, k, tabs=(PR, PG, PB)):
    for t, p in zip((R, G, B), tabs):
        m.b[t + led] = m.f8(WHEEL + m.b[p + k])


@case(0xB798, setup=setup)
def curtain_rainbow(m):
    even = (QR, QG, QB) if m.b[0x159] == 0 else (PR, PG, PB)
    odd = (PR, PG, PB) if m.b[0x159] == 0 else (QR, QG, QB)
    for c in range(15):
        for p in (PR, PG, PB):
            step(m, p + c, 0xBF, True)
        for p in (QR, QG, QB):
            step(m, p + c, 0xBF, False)
        for k in range(6):
            hue(m, grid(m, COLS, 8, c, k), c, odd if k & 1 else even)


@case(0xBA28, setup=setup)
def curtain_wave(m):
    for c in range(15):
        step(m, WP + c, 0x5F, True)
        step(m, WP2 + c, 0x5F, False)
        for k in range(6):
            fwd = (k & 1) == (m.b[0x159] == 0)
            m.b[LV + grid(m, COLS, 8, c, k)] = m.f8(WAVE + m.b[(WP if fwd else WP2) + c])


@case(0xBB06, args=[lambda r: r.randrange(N)], setup=lambda m, r: m.wr(0xE000E018, 4, r.getrandbits(24)))
def random_colour(m, led):
    v = (m.b[0x166] + 1) & 0xFF
    if v > 100:
        v = (m.b[0x166] + 0x9D) & 0xFF
    m.b[0x166] = v
    m.call(0x6FB8, m.io(0xE000E018) & 0xFF)         # srand(SysTick)
    k = m.call(0x15C) + m.b[0x166] & 0x7F
    pal(m, led, k - 0x6A if k > 0x6A else k, PAL2)


def show(m, led):
    m.b[LV + led] = 0xFF
    if sparkle(m):
        m.call(RND, led)


@case(0xBB5E, setup=setup, trials=90)
def bits_rotate(m, down=None):
    down = m.b[0x159] == 0 if down is None else down
    m.b[0x149] += 1
    for c in range(15):
        v = m.b[0x15C3 + c]
        v = (v >> 1 or 0x20) if down else (v << 1 & 0xFF if not v & 0x40 else 1)
        m.b[0x15C3 + c] = v
        for k in range(6):
            if v >> k & 1:
                show(m, grid(m, COLS, 8, c, k))


@case(0xC43C, setup=setup, trials=90)
def bits_rotate_up(m):
    bits_rotate(m, False)


@case(0xBBE4, setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x149, r.choice([0, 1, 7, 13, 14]))), trials=90)
def two_sweeps(m):
    step(m, 0x149, 14, m.b[0x159] == 0)
    p = m.b[0x149]
    for k in (0, 2, 4):
        m.b[LV + grid(m, COLS, 8, p, k)] = 0xFF
    for k in (1, 3, 5):
        m.b[LV + grid(m, COLS, 8, 14 - p, k)] = 0xFF
    if m.b[0x144] == 8:
        for k in (0, 2, 4):
            m.call(RND, grid(m, COLS, 8, p, k))
        for k in (1, 3, 4):                         # off by one column and one row in the original
            m.call(RND, grid(m, COLS, 8, 15 - p, k))


def lanes_hue(m, lanes, leds, order=(0, 1, 2)):
    fwd = m.b[0x159] != 0
    for i in range(lanes):
        for p in (PR, PG, PB):
            step(m, p + i, 0xBF, fwd)
        for led in leds(m, i):
            hue(m, led, i)


def lanes_wave(m, lanes, leds, after=None):
    for i in range(lanes):
        step(m, WP + i, 0x5F, m.b[0x159] != 0)
        for led in leds(m, i):
            m.b[LV + led] = m.f8(WAVE + m.b[WP + i])
            if after:
                after(led)


def ring(m, i): return [grid(m, RING, 12, i, k) for k in range(12)]
def row(m, i): return [grid(m, COLS, 8, k, i) for k in range(15)]
def diag(m, i): return [grid(m, DIAG, 3, i, k) for k in range(3)]
def col(m, i): return [grid(m, COLS, 8, i, k) for k in range(6)]


@case(0xBD04, setup=setup)
def ring_hue(m): lanes_hue(m, 9, ring)


@case(0xBDDA, setup=setup)
def ring_wave(m): lanes_wave(m, 9, ring)


@case(0xBEFC, setup=setup)
def row_hue(m): lanes_hue(m, 6, row)


@case(0xBFCC, setup=setup)
def diag_hue(m): lanes_hue(m, 32, diag)


@case(0xC0A8, setup=setup)
def col_hue(m): lanes_hue(m, 15, col)


@case(0xC394, setup=setup)
def diag_wave(m): lanes_wave(m, 32, diag)


@case(0xC716, setup=setup)
def col_wave(m): lanes_wave(m, 15, col)


@case(0xC328, setup=setup)
def row_wave(m):
    lanes_wave(m, 6, row, (lambda led: m.call(RND, led)) if m.b[0x144] == 8 else None)


def thirds(v, wrap=True):
    """hue index -> the three phase values, 64 apart on the 192 wheel"""
    a = v + 0x40
    b = v + 0x80
    return (a - 0xC0 if a > 0xBF else a) & 0xFFFF, (b - 0xC0 if b > 0xBF else b) & 0xFFFF


@case(0xBE48, setup=lambda m, r: (setup(m, r), [m.b.__setitem__(0x168C + i, r.randrange(0xC0)) for i in range(N)]))
def per_led_hue(m):
    for i in range(N):
        step(m, 0x168C + i, 0xBF, m.b[0x159] != 0)
        v = m.b[0x168C + i]
        g, b = thirds(v)
        m.b[R + i], m.b[G + i], m.b[B + i] = m.f8(WHEEL + v), m.f8(WHEEL + g), m.f8(WHEEL + b)


@case(0xC1C0)
def board_hue(m):
    for p in (0x15B, 0x15C, 0x15D):
        step(m, p, 0xBF, True)
    for i in range(N):
        for t, p in ((R, 0x15B), (G, 0x15C), (B, 0x15D)):
            m.b[t + i] = m.f8(WHEEL + m.b[p])


def meet(m, clear):
    if clear:
        fill(m, LV, 0)
    A, Z = 0x15C3, 0x15D2                           # one byte of row bits per column, two layers
    for k in range(14):
        m.b[A + k] = m.b[A + k + 1]
    for k in range(14, 0, -1):
        m.b[Z + k] = m.b[Z + k - 1]
    m.b[A + 14] = m.b[Z] = 0
    for c in range(15):
        v = m.b[A + c] | m.b[Z + c]
        for k in range(6):
            if v >> k & 1:
                show(m, grid(m, COLS, 8, c, k))


@case(0xC21E, run=[0xB03A], setup=setup, trials=90)
def key_ripple_columns(m): meet(m, True)


@case(0xC2A6, setup=setup, trials=90)
def key_ripple_columns_fade(m): meet(m, False)


@case(0xC3FA, setup=setup, trials=90)
def twinkle(m):
    for i in range(N):
        if m.b[LV + i] == 0:
            show(m, i)
        else:
            m.b[LV + i] -= 1


@case(0xC4A4, run=[0xB01C], setup=lambda m, r: (setup(m, r), [m.b.__setitem__(0x160E + i, r.choice([0xFF, r.randrange(8)])) for i in range(N)],
                                                [m.wr(0x9C00 + 4 * i, 4, r.getrandbits(24) << 8 | i) for i in range(0x90) if r.random() < .5]))
def custom_picture(m):
    if m.b[0x144] == 0xFF:
        return user_picture(m)
    for i in range(N):
        v = m.b[0x160E + i]
        m.b[LV + i] = 0 if v == 0xFF else 0xFF
        if v != 0xFF:
            pal(m, i, m.b[0x144] if m.b[0x144] < 8 else v)


def user_picture(m):
    """0x9C00: 144 words {key position, R, G, B}; only words whose low byte is their own index light up"""
    for i in range(0x90):
        w, led = m.rd(0x9C00 + 4 * i, 4), m.f8(0x15120 + i)
        if w & 0xFF == i:
            m.b[R + led], m.b[G + led], m.b[B + led] = w >> 8 & 255, w >> 16 & 255, w >> 24
            m.b[LV + led] = 0xFF
        else:
            m.b[LV + led] = 0


@case(0xC59A, setup=setup, trials=90)
def key_ripple_cross(m):
    A, Z, Y, X = 0x15C3, 0x15D2, 0x15E1, 0x15F0     # left/right half, each spreading down and up
    b = m.b
    b[A], b[X] = b[A] >> 1, b[X] << 1
    for k in range(1, 15):
        b[A + k - 1] |= b[A + k]
        b[A + k] >>= 1
        b[X + k - 1] |= b[X + k]
        b[X + k] <<= 1
    b[Z + 14], b[Y + 14] = b[Z + 14] >> 1, b[Y + 14] << 1
    for k in range(13, -1, -1):
        b[Z + k + 1] |= b[Z + k]
        b[Z + k] >>= 1
        b[Y + k + 1] |= b[Y + k]
        b[Y + k] <<= 1
    for c in range(15):
        v = b[A + c] | b[Z + c] | b[Y + c] | b[X + c]
        for k in range(6):
            if v >> k & 1:
                show(m, grid(m, COLS, 8, c, k))


@case(0xC678, setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x150, r.choice([0, 1])), m.b.__setitem__(0x1608, r.choice([1, 2, 3, 0x40, 0x20, r.randrange(256)]))), trials=120)
def sine_from_middle(m):
    b, S = m.b, 0x15FF
    for k in range(9):
        b[S + k] = b[S + k + 1]
    for k in range(13, 8, -1):
        b[S + 1 + k] = b[S + k]
    if b[0x150] == 1:
        v = b[0x1608]
        b[0x1608] = v << 1
        if v & 0x40:
            b[0x150] = 0
    else:
        b[0x1608] >>= 1
        if b[0x1608] & 1:
            b[0x150] = 1
    for c in range(15):
        for k in range(6):
            if b[S + c] >> 1 + k & 1:
                show(m, grid(m, COLS, 8, c, k))


@case(0xC776, run=[0xB01C], setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x149, r.choice([0, 5, 0x7E, 0x7F])), m.b.__setitem__(0x165, r.randrange(9))), trials=120)
def breathe(m):
    v = m.f8(DECAY + m.b[0x149])
    m.b[0x14D] = v
    m.b[0x149] += 1
    if m.b[0x149] > 0x7F:
        m.b[0x149] = 0
        if sparkle(m):
            m.b[0x165] += 1
            if m.b[0x165] > 7:
                m.b[0x165] = 0
            for i in range(N):
                pal(m, i, m.b[0x165])
    fill(m, LV, v)


@case(0xC7DC, run=[0xB01C], setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x149, r.choice([0, 5, 0x51, 0x52]))), trials=120)
def snake(m):
    step(m, 0x149, 0x52, m.b[0x159] == 0)
    led = m.f8(0x149BC + m.b[0x149])
    m.b[LV + led] = 0xFF
    if m.b[0x144] < 8:
        paint(m)
    elif m.b[0x144] == 0xFF and m.b[0x140F] == 0:
        for t, k in ((R, 0x1409), (G, 0x140A), (B, 0x140B)):
            m.b[t + led] = m.b[k]
    else:
        m.call(RND, led)


def ring_colour(m, i, how):
    for led in ring(m, i):
        if how == 'fixed':
            pal(m, led, m.b[0x144])
        elif how == 'custom':
            for t, k in ((R, 0x1409), (G, 0x140A), (B, 0x140B)):
                m.b[t + led] = m.b[k]
        else:
            pal(m, led, i, 0x14980)
        m.b[LV + led] = 0xFF


@case(0xC85A, run=[0xB01C], setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x14A, r.randrange(11))), trials=120)
def open_from_centre(m):
    c, i = m.b[0x144], m.b[0x14A]
    if i < 9:
        ring_colour(m, i, 'fixed' if c < 8 else 'table')
        m.b[0x14A] = i + 1
    if c == 0xFF:
        for i in range(9):
            ring_colour(m, i, 'table' if m.b[0x140F] else 'custom')
        m.b[0x14A] = 9


@case(0xDB7C)
def fade_levels(m):
    if m.b[0x151]:
        for i in range(N):
            m.b[LV + i] = max(0, m.b[LV + i] - 1)


# ------------------------------------------------------------ animation starts
def phases(m, table, lanes, leds, dup=False):
    """hue phases of a lane = table offset, +64, +128 on the 192 wheel"""
    for i in range(lanes):
        v = m.f8(table + i)
        a, b = thirds(v)
        v = v - 0xC0 if v > 0xBF else v
        for p, q, x in ((PR, QR, a), (PG, QG, b), (PB, QB, v)):
            m.b[p + i] = x
            if dup:
                m.b[q + i] = x
        for led in leds(m, i):
            for t, x in ((R, a), (G, b), (B, v)):
                m.b[t + led] = m.f8(WHEEL + x)


HUE0 = dict(_149=0, _151=0, _15b=0x40, _15c=0x80, _15d=0)


@case(0xC956, run=[0xB03A], setup=lambda m, r: m.b.__setitem__(0x145, r.choice([0, 0x1C])))
def start_off(m):
    if m.b[0x145] != 0x1C:
        start(m, 0x1C, 400, _149=0, _151=0, _14a=0)


@case(0xC9C4, run=[0xB03A])
def start_curtain_rainbow(m):
    start(m, 0x1A, 80, **HUE0)
    phases(m, 0x14CBB, 15, col, dup=True)
    fill(m, LV, 0xFF)


def same(anim):
    def f(m, r):
        setup(m, r)
        if r.random() < .5:
            m.b[0x145] = anim
    return f


@case(0xCA90, run=[0xB03A, 0xB01C], setup=same(0x17), trials=120)
def start_two_sweeps(m):
    if m.b[0x145] != 0x17:
        start(m, 0x17, 350, _14a=0, _149=0, _14b=0, _151=1)
    if not paint(m) and sparkle(m):
        m.call(0xC9C4)


@case(0xCB14, run=[0xB03A], setup=lambda m, r: (same(0x12)(m, r), m.b.__setitem__(0x15A, r.randrange(10)),
                                               [m.wr(0x9C00 + 4 * i, 4, r.getrandbits(24) << 8 | i) for i in range(0x90) if r.random() < .5]), trials=150)
def start_custom_picture(m):
    if m.b[0x145] != 0x12:
        fill(m, LV, 0)
        m.b[0x145], m.b[0x147], m.b[0x153], m.b[0x151] = 0x12, 1, 0, 0
    if m.b[0x144] == 0xFF:
        user_picture(m)
    else:                                           # profile 1..7 at 0x8200+, 8/9/0 at 0x8080/8100/8180
        base = 0x8080 + 0x80 * ((m.b[0x15A] + 2) % 10)
        for i in range(N):
            m.b[0x160E + i] = m.f8(base + i)
    m.b[0x147] = 1


def bits_start(m, table):
    for c in range(15):
        v = m.f8(table + c)
        m.b[0x15C3 + c] = v
        for k in range(6):
            if v >> k & 1:
                show(m, grid(m, COLS, 8, c, k))


@case(0xCBEA, run=[0xB03A, 0xB01C], setup=same(0x18), trials=120)
def start_bits_rotate(m):
    if m.b[0x145] != 0x18:
        start(m, 0x18, 600, _149=0, _151=1, _159=0)
    paint(m)
    bits_start(m, 0x14D8B)


@case(0xD32E, run=[0xB03A, 0xB01C], setup=same(0x10), trials=120)
def start_bits_rotate_up(m):
    if m.b[0x145] != 0x10:
        start(m, 0x10, 700, _149=0, _151=1)
    paint(m)
    bits_start(m, 0x14D74)


@case(0xCCA0, run=[0xB03A], setup=same(0x11))
def start_snake(m):
    if m.b[0x145] != 0x11:
        start(m, 0x11, 200, _14a=0, _149=0, _14b=0, _151=1, _159=0)


@case(0xCCC8, run=[0xB03A, 0xB01C], setup=same(0xE), trials=120)
def start_sine(m):
    S = 0x15FF
    if m.b[0x145] != 0xE:
        start(m, 0xE, 400, _149=0, _151=1)
        for c in range(15):
            v = m.f8(0x14D5D + c)
            m.b[S + c] = v
            for k in range(6):
                if v >> 1 + k & 1:
                    m.b[LV + grid(m, COLS, 8, c, k)] = 0xFF
        m.b[0x150] = 1
    if not paint(m):
        for c in range(15):
            for k in range(6):
                if m.b[S + c] >> 1 + k & 1:
                    led = grid(m, COLS, 8, c, k)
                    m.b[LV + led] = 0xFF
                    if m.b[0x144] == 8:
                        m.call(RND, led)


@case(0xCDA2, run=[0xB03A])
def start_ring_hue(m):
    start(m, 0x16, 80, _159=0, **HUE0)
    phases(m, 0x14D4B, 9, ring)
    fill(m, LV, 0xFF)


@case(0xD3E0, run=[0xB03A])
def start_diag_hue(m):
    start(m, 0xD, 80, **HUE0)
    phases(m, 0x14D01, 32, diag)
    fill(m, LV, 0xFF)


def wave_start(m, anim, base, table, lanes, leds, hue_start, spark=False):
    if m.b[0x145] != anim:
        start(m, anim, base, _149=0, _14f=0, _151=0)
        for i in range(lanes):
            m.b[WP + i] = m.f8(table + i)
            for led in leds(m, i):
                m.b[LV + led] = m.f8(WAVE + m.b[WP + i])
                if spark and m.b[0x144] == 8:
                    m.call(RND, led)
    if not paint(m):
        m.call(hue_start)


@case(0xCEBE, run=[0xB03A, 0xB01C], setup=same(0x15), trials=120)
def start_ring_wave(m): wave_start(m, 0x15, 100, 0x14D3F, 9, ring, 0xCDA2)


@case(0xD4AA, run=[0xB03A, 0xB01C], setup=same(0xC), trials=120)
def start_diag_wave(m): wave_start(m, 0xC, 80, 0x14CCF, 32, diag, 0xD3E0)


@case(0xD618, run=[0xB03A, 0xB01C], setup=same(0x14), trials=120)
def start_row_wave(m): wave_start(m, 0x14, 100, 0x14D33, 6, row, 0xD54E, True)


@case(0xD7D8, run=[0xB03A, 0xB01C], setup=same(0xA), trials=120)
def start_col_wave(m): wave_start(m, 0xA, 80, 0x14CA7, 15, col, 0xD70C)


@case(0xCF68, run=[0xB03A])
def start_board_hue(m):
    start(m, 3, 200, _14c=1, _14d=0xFF, **HUE0)
    for i in range(N):
        m.b[R + i], m.b[G + i], m.b[B + i] = 0, 0, 0xFF
    fill(m, LV, 0xFF)


@case(0xCFC0, run=[0xB03A, 0xB01C], setup=same(2), trials=120)
def start_breathe(m):
    if m.b[0x145] != 2:
        start(m, 2, 240, _149=0, _14c=1, _14d=0xFF, _151=0)
    if not paint(m):
        m.b[0x165] = 0
        for i in range(N):
            pal(m, i, 0)


def ripple_start(m, anim, base, layers, fade, **kw):
    if m.b[0x145] != anim:
        start(m, anim, base, _151=fade, **kw)
        for k in range(15 * layers):
            m.b[0x15C3 + k] = 0


@case(0xD044, run=[0xB03A, 0xB01C], setup=same(0x13), trials=120)
def start_key_columns(m):
    ripple_start(m, 0x13, 400, 2, 0, _149=0, _14a=0)
    paint(m)


@case(0xD0C0, run=[0xB03A, 0xB01C], setup=same(8), trials=120)
def start_key_columns_fade(m):
    ripple_start(m, 8, 150, 2, 1, _149=0)
    paint(m)


@case(0xD138, run=[0xB03A, 0xB01C], setup=same(0xF), trials=120)
def start_key_cross(m):
    ripple_start(m, 0xF, 240, 4, 1)
    if not paint(m) and m.b[0x144] == 0xFF and m.b[0x140F] == 1:
        for i in range(N):
            pal(m, i, i & 7)


@case(0xD1DC, run=[0xB03A])
def start_per_led_hue(m):
    start(m, 5, 100, _14c=1, _14d=0xFF, _151=0, _149=0, _159=0)
    for i in range(N):
        v = m.f8(0x14D57 + i % 6)
        g, b = thirds(v)
        m.b[0x168C + i] = v
        m.b[R + i], m.b[G + i], m.b[B + i] = m.f8(WHEEL + v), m.f8(WHEEL + g), m.f8(WHEEL + b)
    fill(m, LV, 0xFF)


@case(0xD2A6, run=[0xB01C], setup=same(6), trials=120)
def start_twinkle(m):
    if m.b[0x145] != 6:
        m.h[0x16C], m.b[0x148], m.b[0x149], m.b[0x145], m.b[0x151] = 300, 1, 0, 6, 0
        for i in range(N):
            m.b[LV + i] = m.f8(0x14EE6 + 2 * i)
    if not paint(m):
        for i in range(N):
            m.call(RND, i)


@case(0xD54E, run=[0xB03A], setup=same(4))
def start_row_hue(m):
    if m.b[0x145] != 4:
        start(m, 4, 100, **HUE0)
    phase_start(m, 0x14D39, 6, row)


@case(0xD70C, run=[0xB03A], setup=same(0xB))
def start_col_hue(m):
    if m.b[0x145] != 0xB:
        start(m, 0xB, 80, **HUE0)
    phase_start(m, 0x14CBB, 15, col)


def phase_start(m, table, lanes, leds):
    """as phases(), but relative to the running board phases [0x15B..D]"""
    off = [m.b[a] for a in (0x15B, 0x15C, 0x15D)]
    for i in range(lanes):
        x = [m.f8(table + i) + o for o in off]
        x = [v - 0xC0 if v > 0xBF else v for v in x]
        for p, v in zip((PR, PG, PB), x):
            m.b[p + i] = v
        for led in leds(m, i):
            for t, v in zip((R, G, B), x):
                m.b[t + led] = m.f8(WHEEL + v)
    fill(m, LV, 0xFF)


@case(0xD874, run=[0xB03A, 0xB01C], setup=same(9), trials=120)
def start_key_dark(m):
    if m.b[0x145] != 9:
        start(m, 9, 160, _151=0)
    if not paint(m):
        for i in range(N):
            m.call(RND, i)
    fill(m, LV, 0xFF)
    fill(m, 0x170A, 0x3F)


@case(0xD904, run=[0xB03A, 0xB01C], setup=same(7), trials=120)
def start_key_light(m):
    if m.b[0x145] != 7:
        start(m, 7, 160, _151=0)
    paint(m)
    fill(m, LV, 0)
    fill(m, 0x170A, 0)


@case(0xD976, run=[0xB03A], setup=same(1))
def start_static(m):
    if m.b[0x145] != 1:
        start(m, 1, 300, _151=0)
    m.b[0x14A] = 0


@case(0xD998, setup=lambda m, r: m.b.__setitem__(0x146, r.randrange(21)))
def default_colour(m):
    m.b[0x144], m.b[0x14E] = m.f8(0x14956 + 2 * m.b[0x146]), m.f8(0x14957 + 2 * m.b[0x146])


STARTS = [0xD976, 0xD904, 0xD874, 0xD2A6, 0xD32E, 0xD1DC, 0xCFC0, 0xCF68, 0xCEBE, 0xD618, 0xD7D8, 0xD4AA,
          0xD0C0, 0xD044, 0xD138, 0xCCA0, 0xCCC8, 0xCBEA, 0xCA90, 0xC956, 0xCB14]


@case(0xD9AC, run=[0xD998], setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x146, r.choice(list(range(21)) * 3 + [21, 255])), m.b.__setitem__(0x14E, r.choice([0, 7, 8, 255]))), trials=200)
def start_effect(m):
    e = m.b[0x146]
    if m.b[0x144] > m.b[0x14E] and m.b[0x144] != 0xFF:
        m.b[0x144], m.b[0x14E] = m.f8(0x14956 + 2 * e), m.f8(0x14957 + 2 * e)
    if e < 21:
        m.call(STARTS[e])


STEPS = [0xDA5E, 0xC85A, 0xC776, 0xC1C0, 0xBEFC, 0xBE48, 0xC3FA, 0xC522, 0xC2A6, 0xBC8C, 0xC716, 0xC0A8, 0xC394,
         0xBFCC, 0xC678, 0xC59A, 0xC43C, 0xC7DC, 0xC4A4, 0xC21E, 0xC328, 0xBDDA, 0xBD04, 0xBBE4, 0xBB5E, 0xBA28,
         0xB798, 0xB768, 0xB760, 0xB6FC, 0xB60E]


@case(0xDB9C, setup=lambda m, r: [m.b.__setitem__(a, r.choice([0, 1])) for a in (0x160, 0x162, 0x147)] and m.b.__setitem__(0x145, r.choice(list(range(31)) * 3 + [31])), trials=1500)
def key_light_task(m):
    """composes only when something moved; the "moved" flag is an uninitialised register otherwise"""
    moved = 0x51510000                              # r4 is never set to 0 before use
    if m.b[0x160] and not m.b[0x162]:
        m.b[0x160] = 0
        m.call(0xDB7C)
        moved = 1
    if m.b[0x147] and not m.b[0x162]:
        m.b[0x147] = 0
        if m.b[0x145] < len(STEPS):
            m.call(STEPS[m.b[0x145]])
        moved = 1
    m.call(0xB468)
    if moved:
        m.call(0xB164)
    m.call(0xB118)


@case(0xDCBC, args=[lambda r: r.randrange(N), lambda r: r.randrange(8)])
def set_led_palette_b(m, led, c):
    pal(m, led, c, 0x14926)


@case(0xDCDA, run=[0xB03A, 0xDCBC], args=[lambda r: r.randrange(65536)])
def start_solid(m, base):
    start(m, 3, base, _14a=0, _14b=0, _151=1, _149=0)
    for i in range(N):
        pal(m, i, 4, 0x14926)
    fill(m, LV, 0xFF)


@case(0xDD12, run=[0xB3D0, 0xB45C], setup=lambda m, r: m.b.__setitem__(LV, r.choice([0xFF, 0])))
def toggle_all(m):
    on = m.b[LV] != 0xFF
    fill(m, LV, 0xFF if on else 0)
    m.w[0x174] = m.w[0x174] | 0xF if on else m.w[0x174] & ~0xF


@case(0xDD44, setup=lambda m, r: m.b.__setitem__(0x161, r.randrange(4)))
def fade_tick(m):
    m.b[0x161] += 1
    if m.b[0x161] > 2:
        m.b[0x161], m.b[0x160] = 0, 1


@case(0xDD5C, run=[0xB03A, 0xB01C], setup=setup)
def start_key_light_b(m):
    start(m, 0x1B, 160, _151=0)
    if m.b[0x144] < 8:
        paint(m)
    fill(m, 0x170A, 0)


@case(0xDDA0, run=[0xB03A, 0xB01C], setup=same(0x19), trials=120)
def start_curtain_wave(m):
    if m.b[0x145] != 0x19:
        start(m, 0x19, 80, _149=0, _14f=0, _151=0)
    if m.b[0x144] >= 8:
        return m.call(0xC9C4)
    paint(m)
    for i in range(15):
        v = m.f8(0x14CA7 + i)
        m.b[WP + i] = m.b[WP2 + i] = v
        for led in col(m, i):
            m.b[LV + led] = m.f8(WAVE + v)


@case(0xDE12, run=[0xB03A, 0xB01C, 0xB000], setup=lambda m, r: m.b.__setitem__(0xDE, r.choice([0, 1, 2])))
def start_reset_blink(m):
    fill(m, LV, 0)
    m.h[0x16E] = m.h[0x170] = 600
    for a, v in ((0x149, 0), (0x145, 0x1D), (0x151, 0), (0x164, 0), (0x14A, 0), (0x144, 4), (0x155, 5)):
        m.b[a] = v
    paint(m)
    level_from_table(m)
    if m.b[0xDE] == 1:
        m.b[0xE8] = 1


@case(0xDE64, run=[0xB03A, 0xB01C, 0xB000], setup=setup)
def start_led_test(m):
    m.b[0x155], m.b[0x157] = 5, 3
    level_from_table(m)
    m.h[0x16E] = m.h[0x170] = 2500
    for a, v in ((0x145, 0x1E), (0x14A, 0), (0x14B, 0), (0x151, 0), (0x149, 0)):
        m.b[a] = v
    for i in range(N):
        pal(m, i, 0)
    fill(m, LV, 0x1F)


@case(0xDFF4, setup=lambda m, r: m.h.__setitem__(0x16E, r.choice([0, 1, 2, 500])))
def step_timer(m):
    m.h[0x16E] -= 1
    if m.h[0x16E] == 0:
        m.h[0x16E] = m.h[0x170]
        m.b[0x147] = 1


@case(0xE00C, setup=lambda m, r: [m.h.__setitem__(a, r.choice([0, 1, 9])) for a in (0x168, 0xF6, 0xF8, 0x16A)])
def blink_timers(m):
    for a in (0x168, 0xF6, 0xF8, 0x16A):
        m.h[a] = max(0, m.h[a] - 1)


@case(0xE04A, args=[lambda r: r.randrange(256)])
def limit_blink(m, colour):
    m.h[0x168], m.b[0x154], m.b[0x15E], m.b[0x15F] = 0, 0, colour, 1


@case(0xB086, run=[0xB03A, 0xB04C, 0xB01C, 0xB000], setup=lambda m, r: (COLOUR(m, r), m.wr(0x800C, 1, r.choice([0, 1, 2, 3]))), trials=90)
def load_settings(m):
    start(m, 0, 300, _14a=0, _14b=0, _151=1, _149=0)
    for i in range(N):
        pal(m, i, (i + 2) & 7)
    s = lambda k: m.f8(0x8000 + k)  # noqa: E731
    m.b[0x155], m.b[0x157], m.b[0x15A] = 5, 3, s(3)
    level_from_table(m)
    m.b[0x148], m.b[0x164] = 1, 0
    for a, k in ((0xDE, 10), (0xDF, 11), (0x4C, 12), (0x1DB, 13), (0x4F, 14), (0x1DA, 15), (0x4D, 16)):
        m.b[a] = s(k)
    if m.b[0x4C] < 2:
        m.b[0x40] = m.b[0x4C]
    m.b[0xEE], m.b[0x51] = m.f8(0x9006), m.f8(0x9008)
    m.call(0x4380)
    m.b[0xB2] = m.b[0xD8] = 0
    m.b[0xB7] = m.f8(0x9005)


@case(0xDA5E, run=[0xB03A, 0xB000], setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x14B, r.choice([0, 1, 2])), m.b.__setitem__(0x149, r.choice([0, 5, 10, 11, 12, 16, 17, 20])),
      m.b.__setitem__(0x1CBB, r.choice([9, 10, 0])), m.wr(0x8000, 1, r.choice([0xA5, 0xFF])), m.wr(0x8001, 1, r.randrange(21)), m.wr(0x8004, 1, r.randrange(6)), m.wr(0x8002, 1, r.choice([1, 8, 0xFF]))), trials=300)
def boot_sweep(m):
    k = m.b[0x149]
    if m.b[0x14B] == 0:
        if k < 12:
            for j in (0, 1):
                m.b[LV + m.f8(0x149A4 + 2 * k + j)] = 0xFF
            m.b[0x149] = k = k + 1
        if m.b[0x1CBB] < 10 and k == 12:
            m.b[0x14B], m.b[0x149] = 1, 0
    elif m.b[0x14B] == 1:
        if k < 9:
            for led in ring(m, k):
                m.b[LV + led] = 0xFF
        m.b[0x149] = k + 1
        if k + 1 > 17:
            fill(m, LV, 0)
            if m.f8(0x8000) != 0xA5:
                m.call(0x1DC0)
            for a, o in ((0x146, 1), (0x144, 2), (0x15A, 3), (0x155, 4), (0x157, 5)):
                m.b[a] = m.f8(0x8000 + o)
            m.b[0x148] = 1
            level_from_table(m)
            m.b[0x14E] = m.f8(0x14957 + 2 * m.b[0x146])
            m.call(0xD9AC)
            if m.b[0x144] == 0xFF:
                m.call(0x3B8E)
            m.b[0xE8] = 1
