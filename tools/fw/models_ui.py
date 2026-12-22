"""Models of the panel: draw queue (0xF054-0xF0AA), screens (0x10148-0x12640),
text (0x12708-0x131E0). See difftest.py.

The key/timer code queues UI events (0x10764, ring at 0x20D9, 50 entries); the
state machine 0x10794 turns them into draw commands (0xF092, ring at 0x2075, 100
entries); the pump 0xF0AA executes one command per pass. State: [0x1D9] screen,
[0x1DB] menu cursor, [0x1C0] address of the full-screen picture for command
0x48, [0x1DA] language (0 Chinese, 1 English), [0x1E4] connection screen phase.
"""
from difftest import case

QD, QE, BLIT, FILL, TXT, CJK, NUM, HALF = 0xF092, 0x10764, 0x7BB0, 0x7B4A, 0x1301A, 0x12D0E, 0x1305E, 0x12EAE
FULL = (0, 0, 0x87, 0xF0)
LANG = lambda m: m.b[0x1DA] != 0  # noqa: E731


@case(0xF054, setup=None)
def panel_restart(m):
    m.call(0x78B8)
    m.b[0x1BA] = m.b[0x1B6] = 0
    m.call(0x10714, 0x290000)
    m.call(BLIT, *FULL, m.b[0x1B6] * 0xFD20 + 0x290100)
    m.b[0x1D9] = 0
    m.call(0x7FA4, 30)
    m.call(0x7A90)


@case(0xF092, args=[lambda r: r.randrange(256)], setup=lambda m, r: m.b.__setitem__(0x1B8, r.choice([0, 98, 99])))
def queue_draw(m, c):
    m.b[0x2075 + m.b[0x1B8]] = c
    m.b[0x1B8] += 1
    if m.b[0x1B8] > 99:
        m.b[0x1B8] = 0


# command: (x, y, w, h, address of the picture)
PICT = {0: (*FULL, 0x275FBC),
        1: (0x6A, 0xD1, 22, 22, 0x28A91A), 2: (0x6A, 0xD1, 22, 22, 0x28A552),      # Num (host LED bit 0)
        3: (0x51, 0xD1, 22, 22, 0x289AFA), 4: (0x51, 0xD1, 22, 22, 0x289732),      # Caps
        5: (0x37, 0xD1, 22, 22, 0x28C07E), 6: (0x37, 0xD1, 22, 22, 0x28BCB6),      # Win lock
        9: (0x1E, 0xD1, 23, 23, 0x28B894), 10: (0x1E, 0xD1, 23, 23, 0x28B472),     # USB, 2.4G
        0xE: (0x46, 0x84, 40, 21, 0x289EC2),                                       # charging
        0x51: (0, 0x53, 0x87, 0x38, 0x11CD64), 0x52: (0, 0x53, 0x87, 0x38, 0x130594),
        0x53: (0, 0x53, 0x87, 0x38, 0x1340A4), 0x54: (0, 0x53, 0x87, 0x38, 0x137BB4),
        0x55: (0, 0x53, 0x87, 0x38, 0x14B3E4), 0x56: (0, 0x53, 0x87, 0x38, 0x14EEF4),
        0x5D: (0x29, 0x3A, 50, 28, 0x28CD46), 0x5F: (0x29, 0x3A, 50, 28, 0x28D836),   # volume up
        0x5E: (0x33, 0xC0, 32, 18, 0x28C446), 0x60: (0x33, 0xC0, 32, 18, 0x28C8C6)}   # volume down
for _k in range(6):                                                                # battery 0..5 bars
    PICT[0x10 + _k] = (0x46, 0x84, 40, 21, 0x28636C + 0x690 * _k)
for _k, (_x, _y) in {0x1D: (0x1C, 0x63), 0x1E: (0x5B, 0x63), 0x1F: (0x1C, 0x8E), 0x20: (0x5B, 0x8E),
                     0x65: (0x1C, 0xB9), 0x66: (0x5B, 0xB9)}.items():               # effect cursor
    PICT[_k] = (_x, _y, 17, 2, 0xB4)
for _k in range(9):                                                                # colour cursor 3x3
    PICT[0x22 + _k] = ((0x15, 0x3E, 0x68)[_k % 3], (0x5D, 0x9C, 0xDB)[_k // 3], 11, 2, 0xF8)
for _k, (_x, _y) in {0x37: (0x17, 0x7C), 0x38: (0x55, 0x7C), 0x39: (0x17, 0x60), 0x3A: (0x52, 0x60), 0x3B: (0x17, 0x98),
                     0x3C: (0x52, 0x98), 0x3D: (0x17, 0xD1), 0x3E: (0x1C, 0x93), 0x3F: (0x4D, 0x93), 0x57: (0x52, 0xD1),
                     0x5B: (0x1C, 0x92), 0x5C: (0x4C, 0x92), 0x63: (0x41, 0x7A), 0x64: (0x9C, 0x7A), 0x67: (0x17, 0xD2),
                     0x68: (0x55, 0xD2)}.items():                                   # menu cursors
    PICT[_k] = (_x, _y, 30, 3, 0)
# command: (Chinese x, y, text, size), (English x, y, text, size)
LINK = {0x42: ((0x22, 0xAD, 0xFF20), 0x1E, b'Linking'), 0x43: ((0x14, 0xAD, 0xFF44), 0x1E, b'Fail!!!'),
        0x44: ((0x14, 0xAD, 0xFF38), 0x1E, b'Fail!!!'), 0x45: ((0x14, 0xAD, 0xFEE4), 0x1E, b'Success!'),
        0x46: ((0x22, 0xAD, 0xFF30), 0x1E, b'Pairing'), 0x47: ((0x14, 0xAD, 0x10290), 0x1E, b'Success!')}
CLOCK = {0x4C: (0x1BD, 0x1C8, 0x1B5, 0x1B4, 3), 0x4D: (0x1BC, 0x1C9, 0x1B3, 0x1B2, 0x33),
         0x4E: (0x1BB, 0x1CA, 0x1B1, 0x1B0, 0x63)}


def pump_setup(m, r):
    for a, c in ((0x1D9, [1, 1, 1, 2, 13]), (0xB0, [0, 0, 0, 0, 5]), (0x258, [1, 1, 1, 0]), (0x4C, [0, 1, 2, 3, 4]),
                 (0xDF, [1, 2, 4]), (0xDE, [0, 1, 2]), (0x1DA, [0, 1]), (0xED, [0, 9, 10, 99, 100])):
        m.b[a] = r.choice(c)
    for a in (0x1BB, 0x1BC, 0x1BD):
        m.b[a] = r.randrange(5)
    for a, n in ((0x1C8, 24), (0x1C9, 60), (0x1CA, 60)):
        m.b[a] = r.randrange(n)
    for a in range(0x1B0, 0x1B6):
        m.b[a] = r.randrange(10)
    m.b[0x1B9] = r.choice([5, 98, 99])
    m.b[0x1B8] = r.choice([5, 6, 0])
    m.b[0x2075 + m.b[0x1B9]] = r.randrange(0x70) if m.t % 4 else r.choice([0x4C, 0x4D, 0x4E])


def cstr(m, a):
    s = b''
    while m.f8(a + len(s)):
        s += bytes([m.f8(a + len(s))])
    return s


@case(0xF0AA, run=[0xF092], setup=pump_setup, trials=6000)
def draw_pump(m):
    W = 0xFFFF
    if m.b[0x1D9] == 13 or m.b[0xB0] == 5 or m.b[0x258] == 0 or m.b[0x1B8] == m.b[0x1B9]:
        return
    c = m.b[0x2075 + m.b[0x1B9]]
    m.b[0x1B7] = c
    m.b[0x1B9] += 1
    if m.b[0x1B9] > 99:
        m.b[0x1B9] = 0
    eng, clock_on = LANG(m), m.b[0x1D9] == 1
    if c in PICT:
        m.call(BLIT, *PICT[c])
    elif c == 7:                                    # Windows / Mac / Android / iOS
        a = {0: 0x28B0AA, 1: 0x28ACE2, 3: 0x20CEC, 2: 0x20694}.get(m.b[0x4C])
        if a:
            m.call(BLIT, 5, 0xD1, 22, 22, a)
    elif c == 0xB:                                  # Bluetooth 1..3
        m.call(BLIT, 0x1E, 0xD1, 23, 23, {1: 0x288ACC, 2: 0x288EEE}.get(m.b[0xDF], 0x289310))
    elif c == 0xF:
        m.call(FILL, 0, 0x46, 0x84, 0x6E, 0x99)
    elif c == 0x40:
        m.call(FILL, 0, *FULL)
        m.call(TXT, 10, 0x46, 0xFA88, W, 0, 24, 0)
        if eng:
            m.call(TXT, 0x41, 0x46, 0xFEA0, W, 0, 24, 0)
            m.call(TXT, 0x14, 0x78, 0xFEA8, W, 0, 16, 0)
        else:
            m.call(CJK, 0x41, 0x46, 0xFEBC, W, 0, 24, 0)
            m.call(CJK, 4, 0x78, 0xFEC4, W, 0, 16, 0)
        m.call(TXT, 0x3C, 0x78, None, W, 0, 16, 0)  # "USB Cable!"
    elif c in (0x41, 0x58):
        m.call(TXT, 0, 0x96, 0xFA88, W, 0, 24 if c == 0x41 else 16, 0)
        x = 0x23 if c == 0x41 else 0x22
        if eng:
            m.call(TXT, x, 0x96, None, W, 0, 24, 0)
        else:
            m.call(CJK, x, 0x96, 0xFEE4 if c == 0x41 else 0xFEF8, W, 0, 24, 0)
    elif c in LINK:
        if m.b[0xDE] == 2:
            m.call(TXT, 0x31, 0x8E, 0xFF04, W, 0, 24, 0)
        elif m.b[0xDE] == 1 and m.b[0xDF] in (1, 2, 4):
            m.call(TXT, 0x34, 0x8E, {1: 0xFF0C, 2: 0xFF10, 4: 0xFF14}[m.b[0xDF]], W, 0, 24, 0)
        zh, x, _ = LINK[c]
        if eng:
            m.call(TXT, x, 0xB4, None, W, 0, 24, 0)
        else:
            m.call(CJK, *zh, W, 0, 24, 0)
    elif c == 0x48:
        m.call(BLIT, *FULL, m.w[0x1C0])
    elif c == 0x6B:                                 # the same picture without its 60 title rows
        m.call(BLIT, 0, 60, 0x87, 0xB4, m.w[0x1C0] + 0x3F48)
    elif c == 0x49 and clock_on:
        m.call(NUM, 0x19, 0x53, m.b[0x1C4] + 2000, 4, 0x7FF, 0, 18)
        m.call(TXT, 0x3D, 0x53, 0xFA74, 0x7FF, 0, 18, 0)
    elif c == 0x4A and clock_on:
        m.call(NUM, 0x45, 0x53, m.b[0x1C5], 2, 0x7FF, 0, 18)
        m.call(TXT, 0x57, 0x53, 0xFA74, 0x7FF, 0, 18, 0)
    elif c == 0x4B and clock_on:
        m.call(NUM, 0x60, 0x53, m.b[0x1C7], 2, 0x7FF, 0, 18)
    elif c in CLOCK and clock_on:                   # four passes: tens top, tens bottom, units top, units bottom
        k, val, seen_t, seen_u, x = CLOCK[c]
        p = m.b[k]
        if p < 4:
            digit, seen, dx = (m.b[val] // 10, seen_t, 0) if p < 2 else (m.b[val] % 10, seen_u, 16)
            if m.b[seen] != digit:
                if p & 1:
                    m.b[seen] = digit
                m.call(HALF, x + dx, 0x33 if p & 1 else 0x23, digit + 0x30, W, 0, 32, 0, p & 1)
        if p < 3:
            m.b[k] = p + 1
            queue_draw(m, c)
        else:
            m.b[k] = 0
    elif c == 0x4F:
        v = m.b[0xED]
        if v == 100:
            m.call(NUM, 0x1A, 0x83, 100, 3, 0x7FF, 0, 18)
        else:
            m.call(FILL, 0, 0x1A, 0x83, 0x3A, 0x95)
            m.call(NUM, *((0x2C, 0x83, v, 1) if v < 10 else (0x23, 0x83, v, 2)), 0x7FF, 0, 18)
        m.call(TXT, 0x35, 0x83, 0xFA84, 0x7FF, 0, 18, 0)
    elif c in (0x59, 0x5A):                         # title strip of the brightness / speed screens
        m.call(BLIT, 0, 0, 0x87, 25, {0x59: (0x1C15E4, 0x1C4AA0), 0x5A: (0x1C3042, 0x1C64FE)}[c][eng])
    elif c == 0x62:
        if eng:
            m.call(TXT, 0x19, 0x94, None, W, 0, 16, 0)
        else:
            m.call(CJK, 5, 0x94, 0x102E4, W, 0, 16, 0)
    elif c in (0x69, 0x6A) and clock_on:
        m.call(TXT, 0x53 if c == 0x69 else 0x23, 0x23, 0xFA7C, W, 0, 32, 0)


def queue(m, *cs):
    for c in cs:
        queue_draw(m, c)


def ui_setup(m, r):
    for a, c in ((0xDE, [0, 1, 2]), (0xDF, [1, 2, 4, 8]), (0x55, [0, 0, 1]), (0x56, [0, 1]), (0xEC, range(7)), (0x1DA, [0, 1]),
                 (0x4C, [0, 1, 2, 3]), (0x144, list(range(9)) + [255]), (0x155, range(7)), (0x157, range(7)), (0x146, range(22)),
                 (0x1DD, range(22)), (0x1D9, range(14)), (0x1DB, range(11)), (0x1E4, range(5))):
        m.b[a] = r.choice(list(c))
    m.b[0x1B8] = r.choice([0, 3, 90])


@case(0x10148, run=[0xF092], setup=ui_setup, trials=90)
def home_screen(m):
    m.call(0x7CDC)                                  # read the clock chip
    m.b[0x1B8] = m.b[0x1B9] = 0
    f = m.w[0x174]
    queue(m, 0, 1 if f & 1 else 2, 3 if f & 2 else 4, 5 if f & 8 else 6, 7, {0: 9, 2: 10}.get(m.b[0xDE], 11))
    if m.b[0x55] and not m.b[0x56]:
        queue(m, 0xE)
    elif m.b[0xEC] < 6:
        queue(m, 0x10 + m.b[0xEC])
    for a in (0x1BB, 0x1BC, 0x1BD):
        m.b[a] = 0
    for a in range(0x1B0, 0x1B6):
        m.b[a] = 99
    queue(m, 0x49, 0x4A, 0x4B, 0x4C, 0x6A, 0x4D, 0x69, 0x4E, 0x4F)


CURSOR = (0x1D, 0x1E, 0x1F, 0x20, 0x65, 0x66)       # six effect tiles per page
EPAGE = (0xBDEA4, 0xCDBC4, 0xDD8E4, 0xED604), (0x1C7F5C, 0x1D7C7C, 0x1E799C, 0x1F76BC)
SHOWN = [10, 11, 12, 13, 14, 15, 16, 17, 18, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 19]  # effect at each menu place


@case(0x10310, run=[0xF092], setup=ui_setup, trials=120)
def effect_page(m):
    if m.b[0x146] in SHOWN:
        k = SHOWN.index(m.b[0x146])
        queue(m, 0x48)
        m.w[0x1C0] = EPAGE[LANG(m)][k // 6]
        queue(m, CURSOR[k % 6])
        m.b[0x1DD] = k


@case(0x1061C, setup=ui_setup)
def place_to_effect(m):
    if m.b[0x1DD] < 20:
        m.b[0x146] = SHOWN[m.b[0x1DD]]


@case(0x10714, args=[lambda r: r.randrange(1 << 22)], run=[])
def load_frame_table(m, a):
    m.call(0x6D96, a, 0xC0)
    for i in range(0xC0):
        m.b[0x210B + i] = m.b[0x1F75 + i]


@case(0x10730, run=[0xF092])
def start_picture_player(m):
    m.call(0x7FA4, 50)
    m.b[0x1B6], m.b[0x1D9] = 0, 12
    m.call(0x10714, 0x740000)
    m.b[0x1B6], m.b[0x1E2] = 0, m.b[0x210B]
    m.w[0x1C0] = m.w[0x200] = 0x740100
    queue(m, 0x48)


@case(0x10764, args=[lambda r: r.randrange(256)], setup=lambda m, r: (m.b.__setitem__(0x1D5, r.choice([0, 48, 49])), m.b.__setitem__(0x1E3, r.choice([0, 0, 1])), m.b.__setitem__(0x1D9, r.choice([0, 1]))))
def queue_event(m, e):
    if m.b[0x1E3] and m.b[0x1D9]:
        return
    m.b[0x20D9 + m.b[0x1D5]] = e
    m.b[0x1D5] += 1
    if m.b[0x1D5] > 49:
        m.b[0x1D5] = 0


@case(0x1078A, args=[lambda r: r.randrange(65536)])
def frame_time(m, t):
    m.h[0x1F0], m.h[0x1F2] = t, 0


@case(0x12014, run=[0xF092], setup=ui_setup)
def pairing_screen(m):
    link_screen(m, 2, 0x46)


def link_picture(m): return 0x13B6C4 if m.b[0xDE] == 2 else 0x120874


def link_screen(m, phase, cmd):
    queue(m, 0x48)
    m.w[0x1C0] = link_picture(m)
    m.b[0x1E4] = phase
    m.b[0x1F4] = m.b[0x1F5] = 0
    m.b[0x1F6] = m.b[0x1F7] = 0
    queue(m, cmd)


@case(0x12044, setup=lambda m, r: (m.h.__setitem__(0x1F2, r.choice([0, 24, 499])), m.h.__setitem__(0x1F0, r.choice([25, 500])), m.b.__setitem__(0x1B6, r.randrange(190)),
                                  m.b.__setitem__(0x1D9, r.choice([1, 12, 13])), m.b.__setitem__(0x210C, r.choice([0, 15, 16]))))
def frame_timer(m):
    """frame delays below 16 ms play at 25 ms"""
    m.h[0x1F2] += 1
    if m.h[0x1F2] >= m.h[0x1F0]:
        m.h[0x1F2] = 0
        if m.b[0x1D9] != 13:
            d = m.b[0x210C + m.b[0x1B6]]
            m.h[0x1F0] = 25 if d < 16 else d
        m.call(QE, 0)


MENU = (0x172444, 0x226E1C), (0x182164, 0x236B3C)   # the two menu pages, Chinese / English
MCUR = (0x37, 0x38, 0x67, 0x68)
BRIGHT = [0x124, 0xFE44, 0x1FB64, 0x2F884, 0x3F5A4, 0x4F2C4]
SPEED = [0x5EFE4, 0x6ED04, 0x7EA24, 0x8E744, 0x9E464, 0xAE184]
COLOURS, LINKS, OSS, VOL, LNG = (0xFD324, 0x2073DC), (0x10D044, 0x2170FC), (0x191E84, 0x24685C), (0x1A1BA4, 0x25657C), (0x1B18C4, 0x26629C)


def picture(m, a, *cur):
    queue(m, 0x48)
    if a is not None:
        m.w[0x1C0] = a[LANG(m)] if isinstance(a, tuple) else a
    queue(m, *cur)


def menu(m, place):
    """menu places 1..8 are four tiles on each of two pages"""
    picture(m, MENU[(place - 1) // 4], MCUR[(place - 1) % 4])


@case(0x1207E, run=[0xF092], setup=ui_setup, trials=1500)
def redraw_screen(m):
    s, k = m.b[0x1D9], m.b[0x1DB]
    if s == 1 or (s == 2 and k == 0):
        m.b[0x1D9] = 1
        m.call(0x10148)
        m.call(0xDEEE)
    elif s == 12 or (s == 2 and k == 9):
        m.call(0x10730)
    elif s == 2:
        if 3 <= k <= 8:                             # two places early: tiles 1 and 2 are never drawn
            menu(m, k - 2)
    elif s == 3:
        queue(m, 0x48)
        m.b[0x1DD] = m.b[0x146]
        m.call(0x10310)
    elif s == 4:
        colour_screen(m)
    elif s == 5:
        brightness_screen(m)
    elif s == 6:
        speed_screen(m)
    elif s == 10:
        picture(m, VOL)
    elif s == 11:
        picture(m, LNG, 0x5C if LANG(m) else 0x5B)


@case(0x125B2, run=[0xF092], setup=ui_setup, trials=90)
def colour_screen(m):
    queue(m, 0x48)
    m.w[0x1C0] = COLOURS[LANG(m)]
    c = m.b[0x1DC] = m.b[0x144]
    if c < 9:
        queue(m, 0x22 if c == 8 else 0x23 + c)


@case(0x1248E, run=[0xF092], setup=ui_setup, trials=90)
def brightness_screen(m):
    slider(m, 0x1DE, 0x155, BRIGHT, 0x59)


@case(0x124E6, run=[0xF092], setup=ui_setup, trials=90)
def speed_screen(m):
    slider(m, 0x1DF, 0x157, SPEED, 0x5A)


def slider(m, dst, src, pics, title):
    queue(m, 0x48)
    m.b[dst] = m.b[src]
    if m.b[src] < 6:
        m.w[0x1C0] = pics[m.b[src]]
    queue(m, title)


@case(0x12382, run=[0xF092], setup=ui_setup, trials=90)
def pairing_toggle(m):
    p = m.b[0x1E4]
    if p == 2:                                      # leave the pairing picture
        m.b[0x1D9], m.b[0x1DB] = m.b[0x1ED], m.b[0x1EE]
        m.b[0x1E4] = 0
        m.h[0x1F4] = m.h[0x1F6] = 0
        m.call(0x1207E)
    elif p in (0, 3):
        if p == 0:
            m.b[0x1ED], m.b[0x1EE] = m.b[0x1D9], m.b[0x1DB]
        link_screen(m, 2, 0x46)
        m.b[0x1D9], m.b[0x1DB] = 8, 1


@case(0x12412, run=[0xF092], setup=ui_setup, trials=90)
def linking_screen(m):
    p = m.b[0x1E4]
    if p in (0, 2, 3):
        if p == 0:
            m.b[0x1ED], m.b[0x1EE] = m.b[0x1D9], m.b[0x1DB]
        link_screen(m, 3, 0x42)
        m.b[0x1D9], m.b[0x1DB] = 8, 1


def link_cursor(m):
    de, df = m.b[0xDE], m.b[0xDF]
    k = 0 if de == 0 else 1 if de == 2 else {1: 2, 2: 3, 4: 4}.get(df)
    if k is not None:
        m.b[0x1E0] = k
        queue(m, 0x39 + k)


@case(0x12640, run=[0xF092], setup=ui_setup, trials=90)
def connection_screen(m):
    m.b[0x1EA], m.b[0x1EB], m.b[0x1EC] = m.b[0x1D9], m.b[0x1DB], 1
    m.b[0x1D9], m.b[0x1DB] = 8, 1
    picture(m, LINKS, 0x65)
    link_cursor(m)
    m.h[0x1F4] = m.h[0x1F6] = 0
    m.b[0x1E4] = 0


# ------------------------------------------------------------ the state machine
OSCUR = {0: 0x3E, 1: 0x3F, 3: 0x63, 2: 0x64}
LINKCUR = (0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x57)
SPIN = (0x54, 0x55, 0x56), (0x51, 0x52, 0x53)       # three-step animation, 2.4G / Bluetooth


def sm_setup(m, r):
    ui_setup(m, r)
    b = m.b
    b[0x1D9] = m.t % 14 if r.random() < .5 else r.choice([2, 8, 8, 8, 1])
    b[0x1D6] = r.choice([4, 49])
    b[0x1D5] = r.choice([5, 6, 7, 0]) if r.random() < .97 else b[0x1D6]
    b[0x20D9 + b[0x1D6]] = r.choice([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 12, 13, 14, 14, 14, 15])
    for a, c in ((0x1DB, range(10)), (0x1DC, range(10)), (0x1DE, [0, 1, 4, 5, 6]), (0x1DF, [0, 1, 4, 5, 6]), (0x1E0, range(7)), (0x1E1, range(4)),
                 (0x1E3, [0, 1]), (0x1E5, [0, 1, 2]), (0x1E7, range(6)), (0x1E9, [0, 1]), (0x1E8, [0, 1]), (0x75, [0xE9, 0xEA, 0]), (0xE0, [0, 0, 1]),
                 (0xF5, [0, 1, 2]), (0xEB, [0, 1]), (0x1D4, [0, 1]), (0x1D8, range(5)), (0x210B, range(5)), (0x1B6, range(6)), (0x1E2, range(6)),
                 (0x14E, [7, 8]), (0xEC, [0, 0, 1, 2, 3, 4, 5, 6]), (0x146, [5, 7, 0x13] + list(range(20)))):
        b[a] = r.choice(list(c))
    for a, c in ((0x1F4, [0, 1, 2, 3, 18, 19, 20, 48, 49, 50]), (0x1F6, [0, 1, 2, 8, 9, 10, 28, 29, 30]), (0x1F8, [0, 3, 4]), (0x1FC, [0, 1, 2, 30])):
        m.h[a] = r.choice(c)
    m.w[0x104] = r.choice([0, 1, 2, 3000])
    m.w[0x12E0] = r.choice([0, 1, 1, 2])


@case(0x10794, run=[QD], setup=sm_setup, trials=20000)
def ui_state_machine(m):
    b, h = m.b, m.h
    if b[0x1D5] == b[0x1D6]:
        return
    e = b[0x20D9 + b[0x1D6]]
    b[0x1D7] = e
    b[0x1D6] += 1
    if b[0x1D6] > 49:
        b[0x1D6] = 0
    s = b[0x1D9]
    if s in SCREENS:
        SCREENS[s](m, e)


def go(m, place):
    m.b[0x1D9], m.b[0x1DB] = 2, place
    menu(m, place)


def save(m): m.call(0xDEEE)


def boot_animation(m, e):
    if e:
        return
    b = m.b
    b[0x1B6] += 1
    n, k = b[0x210B], b[0x1B6]
    if k == n - 1:
        m.call(0x1078A, 500)                        # hold the last frame
    if k < n:
        m.w[0x1C0] = 0x290100 + k * 0xFD20
        queue(m, 0x48)
    else:
        m.call(0x1078A, 25)
        if b[0x1DB] == 9:
            m.call(0x10730)
        else:
            m.h[0x10A] = 0
            m.call(0x135EE)
            m.call(0x4A38, m.b[0x21D4])
            b[0x1D9] = 1
            m.call(0x10148)
        if b[0x1E3]:
            m.ioset(0x40044028, 0x10000)


def home(m, e):
    b, f = m.b, m.w[0x174]
    if e == 1:
        queue(m, 1 if f & 1 else 2)
    elif e == 2:
        queue(m, 3 if f & 2 else 4)
    elif e == 3:
        queue(m, 5 if f & 8 else 6)
    elif e == 4:
        queue(m, 7)
    elif e == 5:
        if b[0x55]:
            queue(m, 0xE)
        elif b[0xEC] < 6:
            queue(m, 0x10 + b[0xEC])
        queue(m, 0x4F)
    elif e == 6:
        if b[0x55]:
            queue(m, 0xE)
        else:
            m.call(QE, 5)
    elif e == 7:
        queue(m, {0: 9, 2: 10}.get(b[0xDE], 11))
    elif e == 8:
        go(m, 1)
    elif e == 9:
        b[0x1D9] = 12
        m.call(0x10730)
    elif 10 <= e <= 14 and b[0xEC] == 0:
        m.h[0x1F8] += 1
        if m.h[0x1F8] > 4:                          # flat battery: redraw every fifth event
            m.h[0x1F8] = 0
            m.h[0x1FA] += 1
            queue(m, 0xE if b[0x55] else 0x11)


def menu_screen(m, e):
    b = m.b
    if e in (8, 9):
        k = b[0x1DB] = (0 if b[0x1DB] + 1 > 9 else b[0x1DB] + 1) if e == 8 else (b[0x1DB] - 1 if b[0x1DB] else 9)
        if k == 0:
            b[0x1D9] = 1
            m.call(0x10148)
            save(m)
        elif k == 9:
            m.call(0x10730)
        elif k < 9:
            menu(m, k)
    elif e == 12:
        k = b[0x1DB]
        if k == 1:
            b[0x1D9] = 8
            picture(m, LINKS)
            link_cursor(m)
            m.h[0x1F4] = m.h[0x1F6] = 0
            b[0x1E4] = 0
        elif k == 2:
            b[0x1D9] = 9
            b[0x1E1] = b[0x4C]
            os_picture(m)
        elif k == 3:
            b[0x1D9] = 3
            queue(m, 0x48)
            b[0x1DD] = b[0x146]
            m.call(0x10310)
        elif k == 4:
            if b[0x146] in (5, 7, 0x13):            # these effects have no colour: message for 10 ticks
                m.w[0x1C0] = 0x162724
                queue(m, 0x48, 0x62)
                b[0x1E5] = 10
                return
            b[0x1D9] = 4
            b[0x1DC] = 0 if b[0x144] == 8 else b[0x144] + 1
            colour_picture(m)
        elif k == 5:
            b[0x1D9] = 5
            slider(m, 0x1DE, 0x155, BRIGHT, 0x59)
        elif k == 6:
            b[0x1D9] = 6
            slider(m, 0x1DF, 0x157, SPEED, 0x5A)
        elif k == 7:
            b[0x1D9] = 10
            picture(m, VOL)
        elif k == 8:
            b[0x1D9] = 11
            picture(m, LNG, 0x5C if LANG(m) else 0x5B)
        save(m)
    elif e == 14 and b[0x1E5]:
        b[0x1E5] -= 1
        if b[0x1E5] == 0:
            menu(m, 2)                              # drawn at tile 2 although the cursor is on 4


def os_picture(m):
    picture(m, OSS, *[OSCUR[m.b[0x1E1]]] if m.b[0x1E1] in OSCUR else [])


def colour_picture(m):
    picture(m, COLOURS, *[0x22 + m.b[0x1DC]] if m.b[0x1DC] < 9 else [])


def effect_screen(m, e):
    b = m.b
    if e in (8, 9):
        k = b[0x1DD]
        b[0x1DD] = (0 if k + 1 > 19 else k + 1) if e == 8 else (k - 1 if k else 19)
        m.call(0x1061C)
        m.call(0x10310)
        b[0x155], b[0x157] = 5, 3                   # every new effect starts at full brightness, middle speed
        m.call(0xB000)
        b[0x148], b[0x159], b[0x153] = 1, 0, 0
        m.call(0xD998)
        m.call(0xD9AC)
        save(m)
    elif e == 12:
        go(m, 3)


def colour_pick(m, e):
    b = m.b
    if e in (8, 9):
        k, top = b[0x1DC], b[0x14E]
        b[0x1DC] = (0 if k + 1 & 0xFF > top else k + 1) if e == 8 else (k - 1 if k else top)
        if e == 8:
            b[0x1DC] = 0 if (k + 1 & 0xFF) > top else k + 1
        colour_picture(m)
        b[0x144] = b[0x1DC] - 1 if b[0x1DC] else top
        m.call(0xD9AC)
        save(m)
    elif e == 12:
        go(m, 4)


def slide(cur, val, pics, place, after):
    def f(m, e):
        b = m.b
        if e in (8, 9):
            k, end = b[cur], 5 if e == 8 else 0
            if (k >= 5) if e == 8 else (k == 0):
                return m.call(0xE04A, 7)            # at the stop: blink
            b[cur] = k = k + (1 if e == 8 else -1)
            if k == end:
                m.call(0xE04A, 7)
            queue(m, 0x6B)
            if k < 6:
                m.w[0x1C0] = pics[k]
            b[val] = k
            after(m)
            save(m)
        elif e == 12:
            go(m, place)
    return f


def link_done(m, ok, pic, cmd):
    """message screen; phase 4 closes it after 20 ticks"""
    queue(m, 0x48)
    m.w[0x1C0] = pic
    queue(m, cmd)
    m.b[0x1E4], m.b[0x1D4] = 4, ok
    m.h[0x1F4] = 0


GOOD, BAD = 0x152A04, 0x162724


def link_pick(m, e):
    b, h = m.b, m.h
    if e in (8, 9):
        b[0x1E4] = 0
        k = b[0x1E0]
        b[0x1E0] = (0 if k + 1 > 5 else k + 1) if e == 8 else (k - 1 if k else 5)
        picture(m, LINKS, *[LINKCUR[b[0x1E0]]] if b[0x1E0] < 6 else [])
    elif e == 12:
        k = b[0x1E0]
        if b[0xE0] or b[0x1E4] == 3:                # a press while pairing or linking only cancels the picture
            b[0xE0] = b[0x1E4] = 0
            picture(m, LINKS)
        elif k == 5 or (k == 0 and b[0xDE] == 0):
            go(m, 1)
        elif k == 0:
            b[0xDE] = 0
            save(m)
            m.call(0x20C6)
            m.call(0x4A82)
            b[0xE0] = b[0x12EC] = 0
            m.call(0xC5E)
            b[0x1E4] = 1
            queue(m, 0x40)
            h[0x108], b[0xAC], b[0xEB] = 100, 1, 0
        else:
            if k < 5:
                slot = {1: None, 2: 1, 3: 2, 4: 4}[k]
                if slot is None:
                    if b[0xDE] != 2:
                        b[0xEB] = 0
                    b[0xDE] = 2
                else:
                    b[0xDE] = 1
                    if b[0xDF] != slot:
                        b[0xEB] = 0
                    b[0xDF] = slot
                m.call(0x20C6)
                save(m)
                m.call(0xD0A)
                m.call(0x4A90 if slot is None else 0x4A9E)
                h[0x1FC], b[0xF5], b[0xE0], b[0x12EC] = 30, 2, 0, 0
                m.call(0x4B28)
            picture(m, LINKS, *[LINKCUR[k]] if k < 5 else [])
            h[0x1F4] = 0
    elif e == 13:                                   # menu key released before the 3 s hold
        if b[0x1E0] == 5:
            h[0x1FC] = 0
        elif h[0x1FC]:
            h[0x1FC] = 0
            if b[0xF5]:
                b[0xF5], b[0x1E4] = 0, 3
                h[0x1F4] = h[0x1F6] = 0
                queue(m, 0x48)
                m.w[0x1C0] = link_picture(m)
                queue(m, 0x42)
    elif e == 14:
        link_tick(m)


def spin(m, k): queue(m, SPIN[m.b[0xDE] != 2][k])


def link_tick(m):
    b, h = m.b, m.h
    if h[0x1FC] and b[0xDE]:
        h[0x1FC] -= 1
        if h[0x1FC] == 0 and b[0xF5]:               # held 3 s: pairing request, twice
            b[0xF5] -= 1
            h[0x1FC], b[0xFD], b[0xE9] = 5, 0x51, 1
    if m.w[0x104] and b[0xE0]:
        m.w[0x104] -= 1
        if m.w[0x104] == 0:                           # pairing timed out
            b[0xE0] = 0
            link_done(m, 0, BAD, 0x43)
            m.call(0x4380)
    p = b[0x1E4]
    if p == 0:
        h[0x1F4] += 1
        if h[0x1F4] > 3:                            # blink the cursor, 400 ms
            h[0x1F4] = 0
            h[0x1F6] += 1
            if h[0x1F6] & 1 and h[0x1FC] == 0:
                picture(m, LINKS)
            elif b[0x1E0] < 6:
                queue(m, LINKCUR[b[0x1E0]])
    elif p == 1:                                    # waiting for USB
        h[0x1F4] += 1
        if h[0x1F4] >= 20 and m.w[0x12E0] == 1:
            link_done(m, 1, GOOD, 0x41)
        elif h[0x1F4] > 49:
            link_done(m, 0, BAD, 0x58)
    elif p == 3:                                    # reconnecting: 1..9 s
        h[0x1F4] += 1
        if h[0x1F4] > 2:
            h[0x1F4] = 0
            h[0x1F6] += 1
            n = h[0x1F6]
            if n >= 10 and b[0xEB]:
                link_done(m, 1, GOOD, 0x45)
                m.call(0x4380)
            elif n < 30:
                spin(m, n % 3)
            else:
                link_done(m, 0, BAD, 0x44)
                m.call(0x4380)
    elif p == 2:                                    # pairing
        if b[0xEB] and not b[0xE0]:
            link_done(m, 1, GOOD, 0x47)
        else:
            h[0x1F4] += 1
            if h[0x1F4] > 2:
                h[0x1F4] = 0
                h[0x1F6] = 0 if h[0x1F6] + 1 > 2 else h[0x1F6] + 1
                spin(m, h[0x1F6])
    elif p == 4:                                    # result shown for 2 s
        h[0x1F4] += 1
        if h[0x1F4] > 19:
            if b[0x1D4] == 0 and b[0xDE]:
                picture(m, LINKS)
            else:
                go(m, 1)
            b[0xE1] = b[0x1E4] = 0
            m.call(0x4380)


def os_pick(m, e):
    b = m.b
    if e in (8, 9):
        k = b[0x1E1]
        b[0x1E1] = (0 if k + 1 > 1 else k + 1) if e == 8 else (k - 1 if k else 1)
        os_picture(m)
    elif e == 12:
        b[0x4C] = b[0x1E1]
        go(m, 2)
        save(m)


def volume(m, e):
    b = m.b
    if e in (8, 9):
        b[0x5A], b[0x75], b[0x76], b[0x1E8] = 1, 0xE9 if e == 8 else 0xEA, 0, e == 8
        if b[0x1E9] == 0:
            b[0x1E9], b[0x1E6], b[0x1E7] = 1, 0, 5
    elif e in (10, 11):
        b[0x5A], b[0x75], b[0x76] = 1, 0, 0
    elif e == 12:
        go(m, 7)
    elif e == 14 and b[0x1E9] and b[0x1E7]:
        b[0x1E7] -= 1
        if b[0x1E7] == 1 and b[0x75] in (0xE9, 0xEA):
            b[0x1E7] = 5                            # still turning
        if b[0x1E7] == 0:
            b[0x1E9] = 0
            picture(m, VOL)
        else:
            queue(m, ((0x60, 0x5E), (0x5F, 0x5D))[b[0x1E8] != 0][b[0x1E7] & 1])


def language(m, e):
    if e in (8, 9):
        m.b[0x1DA] = m.b[0x1DA] == 0
        picture(m, LNG, 0x5C if LANG(m) else 0x5B)
        save(m)
    elif e == 12:
        go(m, 8)


def player(m, e):
    b = m.b
    if e == 0:
        k = b[0x1B6] + 1 & 0xFF
        b[0x1B6] = k = 0 if k >= b[0x1E2] else k
        m.w[0x1C0] = k * 0xFD20 + m.w[0x200]
        queue(m, 0x48)
    elif e == 8:
        b[0x1DB], b[0x1D9] = 0, 1
        m.call(0x10148)
        save(m)
    elif e == 9:
        go(m, 8)


def factory_test(m, e):
    b = m.b
    if e:
        return
    k = b[0x1D8]
    if k < 4:                                       # red, green, blue, white on panel and both lights
        m.call(FILL, (0xF800, 0x7E0, 0x1F, 0xFFFF)[k], *FULL)
        for i in range(0x53):
            led = m.f8(0x149BC + i)
            for c, t in enumerate((0x179C, 0x18C2, 0x19E8)):
                m.h[t + 2 * led] = 0x7F if k in (c, 3) else 0
        m.call(0x6C16, k)
    b[0x1D8] = 0 if k + 1 > 3 else k + 1


SCREENS = {0: boot_animation, 1: home, 2: menu_screen, 3: effect_screen, 4: colour_pick,
           5: slide(0x1DE, 0x155, BRIGHT, 5, lambda m: m.call(0xB000)),
           6: slide(0x1DF, 0x157, SPEED, 6, lambda m: m.b.__setitem__(0x148, 1)),
           8: link_pick, 9: os_pick, 10: volume, 11: language, 12: player, 13: factory_test}
