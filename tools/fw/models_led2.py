"""Models of the second light (10 LEDs, 0xE070-0xF010). See difftest.py.

State: [0x181] running animation, [0x182] phase, [0x183] direction, [0x188]
effect, [0x189] colour (0-7, 8 rainbow, 0xFF custom), [0x18A] speed, [0x18C]
brightness, [0x196] step time base. Per LED: R 0x1D2E, G 0x1D38, B 0x1D42,
level 0x1D4C; hue positions are 16-bit at 0x1D06.
"""
from difftest import case

R, G, B, LV, POS, WAVE, N = 0x1D2E, 0x1D38, 0x1D42, 0x1D4C, 0x1D06, 0x1D24, 10
PAL2, HUE, SINE, DECAY = 0x14FE1, 0x151EE, 0x1542F, 0x14DA2     # 192 x 3 hue wheel; 97-byte wave


def setup(m, r):
    m.b[0x189] = r.choice([0, 3, 7, 8, 0xFF, 0xFF])
    m.b[0x140F] = r.choice([0, 1])
    m.b[0x18A] = r.randrange(8)
    m.b[0x188] = r.randrange(6)
    m.b[0x183] = r.choice([0, 1])
    m.b[0x159] = r.choice([0, 1])
    m.b[0x190] = r.randrange(8)
    for i in range(16):
        m.h[POS + 2 * i] = r.randrange(0xC0) if i < 10 or r.random() < .5 else 0


def paint(m, rgb, n=N):
    for i in range(n):
        m.b[R + i], m.b[G + i], m.b[B + i] = rgb


def pal(m, c): return [m.f8(PAL2 + 3 * c + k) for k in range(3)]


def custom(m): return m.b[0x140C], m.b[0x140E], m.b[0x140D]     # stored R, B, G


def level(m, v, n=N):
    for i in range(n):
        m.b[LV + i] = v


def begin(m, anim, base):
    m.b[0x181] = anim
    m.h[0x196] = base
    timing(m)
    m.b[0x182] = m.b[0x186] = 0


@case(0xE070, setup=setup)
def timing(m):
    s = m.f8(0x15522 + m.b[0x18A])
    m.b[0x18B] = s
    m.h[0x192] = m.h[0x194] = s * m.h[0x196] // 400


@case(0xE08E, run=[0xE070], setup=setup)
def start_dark(m):
    begin(m, 6, 400)
    level(m, 0)


def keep_phase(anim):
    def f(m, r):
        setup(m, r)
        if r.random() < .5:
            m.b[0x181] = anim
    return f


@case(0xE0B6, run=[0xE070], setup=keep_phase(4), trials=90)
def start_breathe(m):
    p = m.b[0x182] if m.b[0x181] == 4 else 0
    begin(m, 4, 80)
    m.b[0x182] = p
    c = m.b[0x189]
    if c != 0xFF and c >= 8:
        m.b[0x190] = 0
    paint(m, custom(m) if c == 0xFF else pal(m, c) if c < 8 else (0xFF, 0, 0))
    level(m, 0)


@case(0xE94A, run=[0xE070], setup=keep_phase(0x1F), trials=90)
def start_breathe_b(m):
    p = m.b[0x182] if m.b[0x181] == 0x1F else 0
    begin(m, 0x1F, 80)
    m.b[0x182] = p
    paint(m, custom(m) if m.b[0x189] == 0xFF else pal(m, m.b[0x189]))
    level(m, 0)


@case(0xE15A, run=[0xE070], setup=setup)
def start_board_hue(m):
    begin(m, 2, 200)
    paint(m, (0xFF, 0, 0))
    level(m, 0xFF)


@case(0xE1A2, run=[0xE070], setup=setup)
def start_static(m):
    begin(m, m.b[0x188], 100)
    paint(m, custom(m) if m.b[0x189] == 0xFF else pal(m, m.b[0x189]))
    level(m, 0xFF)
    if m.b[0x189] == 8:
        m.call(0xE15A)


def positions(m):
    for i in range(N):
        m.h[POS + 2 * i] = m.f8(0x1549A + i)


@case(0xE21E, run=[0xE070], setup=setup)
def start_scanner(m):
    begin(m, 5, 60)
    m.h[0x198], m.b[0x183] = 3, 0
    if m.b[0x189] < 8:
        paint(m, pal(m, m.b[0x189]))
    else:
        positions(m)


@case(0xE288, run=[0xE070], setup=setup)
def start_flow_hue(m):
    begin(m, 0, 60)
    m.b[0x183] = 0
    positions(m)
    level(m, 0xFF)


@case(0xE2C2, run=[0xE070], setup=setup)
def start_flow_wave(m):
    """the custom colour is copied R, G, B here and R, B, G everywhere else"""
    begin(m, 1, 60)
    c = m.b[0x189]
    if c < 8 or (c == 0xFF and m.b[0x140F] == 0):
        paint(m, pal(m, c) if c < 8 else [m.b[a] for a in (0x140C, 0x140D, 0x140E)])
        for i in range(N):
            m.b[WAVE + i] = m.f8(0x15490 + i)
            m.b[LV + i] = m.f8(SINE + m.b[WAVE + i])
    else:
        m.call(0xE288)


@case(0xE35E, setup=lambda m, r: m.b.__setitem__(0x188, r.choice([0, 1, 2, 3, 4, 5, 6, 255])))
def start_effect(m):
    if m.b[0x188] > 5:
        m.b[0x188] = 0
    m.call([0xE2C2, 0xE0B6, 0xE15A, 0xE1A2, 0xE21E, 0xE08E][m.b[0x188]])


@case(0xE3A4, setup=lambda m, r: (m.b.__setitem__(0x181, r.choice([0, 1, 4, 5])), m.b.__setitem__(0x18C, r.randrange(8))))
def brightness(m):
    v = m.f8(0x1551A + m.b[0x18C])
    if m.b[0x181] not in (1, 4):
        v >>= 2
    m.b[0x18D] = v >> 1


@case(0xE3C4)
@case(0xE570, run=[0xE3C4])
def clear(m):
    level(m, 0)


@case(0xE3D6, run=[0xE3C4], setup=lambda m, r: (m.wr(0x8006, 1, r.randrange(6)), m.wr(0x8007, 1, r.choice([0, 8, 0xFF]))))
def load_settings(m):
    clear(m)
    for a, k in ((0x188, 6), (0x189, 7), (0x18C, 8), (0x18A, 9)):
        m.b[a] = m.f8(0x8000 + k)
    m.b[0x18E] = m.f8(0x151E3 + 2 * m.b[0x188])
    m.b[0x183] = 0
    for f in (0xE3A4, 0xE070, 0xE35E):
        m.call(f)
    m.b[0x183] = m.b[0x18F] = 0
    if m.b[0x189] == 0xFF:
        m.call(0x3B8E)


@case(0xE43E, setup=lambda m, r: m.b.__setitem__(0x163, r.choice([0, 0, 1])))
def compose(m):
    """brightness * level * colour / 255^2, stored G, R, B at the LED's place in the 0x1F57 stream"""
    for i in range(N):
        a = 0x1F57 + 3 * m.f8(0x154A5 + i)
        for k, t in ((1, R), (0, G), (2, B)):
            m.b[a + k] = 0 if m.b[0x163] else m.b[0x18D] * m.b[LV + i] * m.b[t + i] // 0xFE01


@case(0xE50A, run=[0xB03A], setup=lambda m, r: (m.b.__setitem__(0x14A, r.choice([0, 1, 3, 5, 6, 0x7F, 0xFF])), m.b.__setitem__(0xDE, r.choice([0, 1]))), trials=90)
def reset_blink(m):
    k = m.b[0x14A]
    level(m, 0 if k & 1 else 0x1F)
    if k == 3:
        m.call(0x4AF4)
    m.b[0x14A] = k + 1
    if 5 < m.b[0x14A] < 0x80:
        for i in range(0x7E):
            m.b[0x1C88 + i] = 0
        m.call(0x1DC0)
        if m.b[0xDE]:
            m.call(0xC5E)
        for f in (0xB086, 0xE3D6, 0xF054, 0x4A82):
            m.call(f)


@case(0xE572, setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x182, r.choice([0, 0x7E, 0x7F, 0xFF])), m.b.__setitem__(0x140F, r.choice([0, 1, 2]))), trials=120)
def breathe(m):
    c, custom_mode = m.b[0x189], m.b[0x140F]
    rainbow = c == 8 or (c == 0xFF and custom_mode == 1)
    m.b[0x182] += 1
    if m.b[0x182] > 0x7F:
        m.b[0x182] = 0
        if rainbow:
            m.b[0x190] += 1
            if m.b[0x190] > 7:
                m.b[0x190] = 0
    if c < 8:
        paint(m, pal(m, c))
    elif rainbow:
        paint(m, pal(m, m.b[0x190]))
    elif c == 0xFF and custom_mode == 0:
        paint(m, custom(m))
    level(m, m.f8(DECAY + m.b[0x182]))


@case(0xE63E, setup=setup)
def static(m):
    paint(m, custom(m) if m.b[0x189] == 0xFF else pal(m, m.b[0x189]))
    level(m, 0xFF)


def wheel(m, p): return [m.f8(HUE + 3 * p + k) for k in range(3)] if p < 0xC0 else (0, 0, 0)


@case(0xE698, setup=lambda m, r: m.b.__setitem__(0x182, r.choice([0, 0xBE, 0xBF, 0x60])))
def board_hue(m):
    m.b[0x182] += 1
    if m.b[0x182] > 0xBF:
        m.b[0x182] = 0
    paint(m, wheel(m, m.b[0x182]))


def move(m, a, top, fwd):
    v = m.h[a]
    if fwd:
        v = v + 1 & 0xFFFF
        m.h[a] = 0 if v > top else v
    else:
        m.h[a] = top if v == 0 else v - 1


def put(m, i, rgb): m.b[R + i], m.b[G + i], m.b[B + i] = rgb


@case(0xE6DC, setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x191, r.choice([0, 7, 8])), m.h.__setitem__(0x198, r.choice([1, 2, 3, 6, 0x180, 0x300, 0x600]))), trials=150)
def scanner(m):
    """two lit neighbours run to the end and back, one position every 8 steps"""
    if m.b[0x189] < 8:
        paint(m, pal(m, m.b[0x189]))
    else:
        for i in range(N):
            move(m, POS + 2 * i, 0xBF, False)
            put(m, i, wheel(m, m.h[POS + 2 * i]))
    m.b[0x191] += 1
    if m.b[0x191] > 7:
        m.b[0x191] = 0
        v = m.h[0x198]
        if m.b[0x183] == 0:
            v = 3 if v == 1 else v << 1 & 0xFFFF
            if v == 0x300:
                m.b[0x183] = 1
        elif v == 0x300:
            v = 0x180
        else:
            v >>= 1
            if v == 1:
                m.b[0x183] = 0
        m.h[0x198] = v
        for i in range(N):
            m.b[LV + i] = 0xFF if v >> i & 1 else 0


def wave_step(m, a):
    v = m.b[a]
    if m.b[0x159]:
        v = v + 1 & 0xFF
        m.b[a] = 0 if v > 0x5F else v
    else:
        m.b[a] = 0x5F if v == 0 else v - 1


@case(0xE7BC, setup=lambda m, r: (setup(m, r), [m.b.__setitem__(WAVE + i, r.randrange(0x60)) for i in range(10)]))
def flow_wave(m):
    for i in range(N):
        wave_step(m, WAVE + i)
        m.b[LV + i] = m.f8(SINE + m.b[WAVE + i])


@case(0xE808, setup=setup)
def flow_hue(m):
    for i in range(N):
        move(m, POS + 2 * i, 0xBF, m.b[0x183] == 1)
        put(m, i, wheel(m, m.h[POS + 2 * i]))


@case(0xE876, setup=lambda m, r: [m.b.__setitem__(a, r.choice(c)) for a, c in ((0x1D9, [0, 1, 1, 13]), (0x18F, [0, 0, 0, 1]), (0x180, [0, 1, 1]), (0x181, list(range(9))), (0x187, [0, 1]))], trials=150)
def second_light_task(m):
    if m.b[0x1D9] == 13 or m.b[0x18F]:
        return
    if m.b[0x180]:
        m.b[0x180] = 0
        if m.b[0x181] < 8:
            m.call([0xE808, 0xE7BC, 0xE698, 0xE63E, 0xE572, 0xE6DC, 0xE570, 0xE50A][m.b[0x181]])
        m.b[0x187] = 1
    if m.b[0x187]:
        m.call(0xE43E)


@case(0xE936, setup=setup)
def default_colour(m):
    m.b[0x189], m.b[0x18E] = m.f8(0x151E2 + 2 * m.b[0x188]), m.f8(0x151E3 + 2 * m.b[0x188])


@case(0xE9BC, setup=lambda m, r: (setup(m, r), m.b.__setitem__(0x182, r.choice([0, 0x7E, 0x7F, 0x90]))), trials=90)
def breathe_b(m):
    m.b[0x182] += 1
    if m.b[0x182] > 0x7F:
        m.b[0x182] = 0
        m.b[0x189] += 1
        if m.b[0x189] > 7:
            m.b[0x189] = 0
    if m.b[0x189] == 0xFF:
        paint(m, custom(m))
        level(m, m.b[0x182])
    else:
        paint(m, pal(m, m.b[0x189]))
        level(m, m.f8(DECAY + m.b[0x182]))


def pair(m, i): return m.f8(0x154B0 + 2 * i), m.f8(0x154B1 + 2 * i)


@case(0xEA40, run=[0xE070], setup=setup)
def start_pairs_wave(m):
    begin(m, 0x1A, 160)
    for i in range(16):
        v = m.f8(0x154D1 + i)
        m.b[WAVE + i] = v
        for led in pair(m, i):
            m.b[LV + led] = v
        rgb = pal(m, m.b[0x189])                    # read after the level stores
        for led in pair(m, i):
            put(m, led, rgb)


@case(0xEAAC, setup=lambda m, r: (setup(m, r), [m.b.__setitem__(WAVE + i, r.randrange(0x60)) for i in range(16)]))
def pairs_wave(m):
    for i in range(16):
        wave_step(m, WAVE + i)
        v = m.f8(SINE + m.b[WAVE + i])
        for led in pair(m, i):
            m.b[LV + led] = v


@case(0xEB0C, run=[0xE070], setup=setup)
def start_pairs_hue(m):
    begin(m, 0x1B, 60)
    for i in range(16):
        p = m.f8(0x154E2 + i)
        for led in pair(m, i):
            m.h[POS + 2 * led] = p
            put(m, led, wheel(m, p))
    level(m, 0xFF)


@case(0xEB86, setup=setup)
def pairs_hue(m):
    for i in range(16):
        for led in pair(m, i):
            move(m, POS + 2 * i, 0xBF, m.b[0x183] == 1)     # both LEDs of a pair step it
            put(m, led, wheel(m, m.h[POS + 2 * i]))


@case(0xEC0C, run=[0xE070], setup=setup)
def start_two_dots(m):
    begin(m, 0x18, 600)
    m.h[POS] = 0
    m.b[LV] = m.b[LV + 9] = 0x40
    paint(m, pal(m, m.b[0x189]))


@case(0xEC68, setup=lambda m, r: (setup(m, r), m.h.__setitem__(POS, r.choice([0, 1, 8, 9]))))
def two_dots(m):
    move(m, POS, 9, m.b[0x159] != 0)
    p = m.h[POS]
    for t in (0x154A5 + p, 0x154AE - p):
        m.b[LV + m.f8(t)] = 0x40


POS2 = 0x1D1A                                       # second, 8-bit position per LED


@case(0xECB0, run=[0xE070], setup=setup)
def start_two_comets(m):
    begin(m, 0x19, 50)
    for i in range(N):
        led, p = m.f8(0x154A5 + i), m.rd(0x154F2 + 2 * i, 2)
        m.h[POS + 2 * led] = p
        put(m, led, wheel(m, p))
    second_comet(m, lambda led, i: m.f8(0x154F2 + 2 * i))
    level(m, 0xFF)


def second_comet(m, pos):
    for i in range(N):
        led = m.f8(0x154AE - i)
        p = pos(led, i)
        m.b[POS2 + led] = p
        if m.b[R + led] + m.b[G + led] + m.b[B + led] == 0:
            put(m, led, wheel(m, m.b[POS2 + led]))


@case(0xEDD8, setup=lambda m, r: (setup(m, r), [m.h.__setitem__(POS + 2 * i, r.choice([0, 0x2FF, 0x2FE, r.randrange(0x300)])) for i in range(10)]))
def two_comets(m):
    """the 192-step wheel followed by 576 dark steps; the second comet's position is one
    byte, so its 0x2FF limit never applies and it wraps at 256 instead"""
    fwd = m.b[0x183] != 0
    for i in range(N):
        led = m.f8(0x154A5 + i)
        move(m, POS + 2 * led, 0x2FF, fwd)
        put(m, led, wheel(m, m.h[POS + 2 * led]))
    second_comet(m, lambda led, i: m.b[POS2 + led] + (1 if fwd else -1))


@case(0xEEF8, setup=lambda m, r: m.b.__setitem__(0xDE, r.choice([0, 1])))
def start_reset_blink(m):
    m.h[0x194] = m.h[0x192] = 1000
    m.b[0x18D], m.b[0x181], m.b[0x182], m.b[0x186] = 0x20, 7, 0, 0
    level(m, 0)
    paint(m, (0xFF,) * 3)
    m.b[0x180] = 1
    if m.b[0xDE] == 1:
        m.b[0xE8] = 1


@case(0xEF4A)
def start_test(m):
    m.h[0x194] = m.h[0x192] = 2500
    m.b[0x18D], m.b[0x181], m.b[0x182], m.b[0x186] = 0x20, 0x1E, 0, 0
    level(m, 0x40)
    paint(m, (0xFF, 0, 0))
    m.b[0x180] = 1


@case(0xEF8E, setup=lambda m, r: m.b.__setitem__(0x14A, r.randrange(4)))
def test_colour(m):
    if m.b[0x14A] < 3:
        paint(m, [(0xFF, 0, 0), (0, 0xFF, 0), (0, 0, 0xFF)][m.b[0x14A]])


@case(0xEFF8, setup=lambda m, r: m.h.__setitem__(0x194, r.choice([0, 1, 2])))
def step_timer(m):
    m.h[0x194] -= 1
    if m.h[0x194] == 0:
        m.h[0x194], m.b[0x180] = m.h[0x192], 1


@case(0xF010, setup=lambda m, r: m.b.__setitem__(0x184, r.randrange(6)))
def tick5(m):
    m.b[0x184] += 1
    if m.b[0x184] > 4:
        m.b[0x184], m.b[0x185] = 0, 1
