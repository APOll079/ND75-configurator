"""Models of the key path (scan, debounce, Fn table, mode keys, key map, reports, macros,
the recorder) and of the configuration packets over USB, 0x1F56-0x42CE. See difftest.py.

A key event is [0x45] matrix position, [0x46] code, [0x49] pressed, [0x48] Fn held.
"""
from difftest import case, dice
from models_panel import P0, P1, P2, P3, hi, lo
from models_radio import draw_bars                          # noqa: F401

BIT, POS, DEF, FN = 0x148C4, 0x1462C, 0x146D4, 0x1477C
MODS, SLOTS, NK = 0x99, 0x9B, 0x1381


def pick(m, r, a, *v): m.b[a] = r.choice(v)


# ------------------------------------------------------------ reports
@case(0x1FEE)
def report_ids(m):
    for a, v in ((0x9A, 0), (0x74, 3), (0x70, 2), (0x1380, 1), (0x8C, 6), (0x80, 5)):
        m.b[a] = v


@case(0x2016)
@case(0x2090)
def nothing(m): pass


def release_all(m):
    b = m.b
    for lo_, n, flag in ((0x99, 8, 0x58), (0x1381, 15, 0x5C), (0x75, 2, 0x5A), (0x71, 1, 0x5B), (0x8D, 4, 0x59)):
        if any(b[lo_ + k] for k in range(n)):
            b[flag] = 1
            if flag == 0x58:
                b[0x47] = 0
            for k in range(n):
                b[lo_ + k] = 0


def sparse(m, r):
    for a, n in ((0x99, 8), (0x1381, 15), (0x75, 2), (0x71, 1), (0x8D, 4)):
        if r.random() < .5:
            for k in range(n):
                m.b[a + k] = 0


@case(0x20C6, setup=sparse, trials=200)
def release_everything(m): release_all(m)


def key_setup(m, r):
    b = m.b
    b[0x46] = r.choice([r.randrange(256), r.randrange(0x78), r.randrange(0x78), r.randrange(0xA8, 0xE8)])
    b[0x49], b[0x47] = r.choice([0, 1, 1]), r.randrange(6)
    if r.random() < .6 and b[0x46]:
        b[SLOTS + r.randrange(5)] = b[0x46]


def report_key(m):
    """a code becomes a modifier bit, a consumer usage, a system key, one of five slots, or an N-key bit"""
    b = m.b
    c, down = b[0x46], b[0x49] == 1
    bit = m.f8(BIT + (c & 7))
    if 0xE0 <= c < 0xE8:
        b[0x58] = 1
        b[MODS] = b[MODS] | bit if down else b[MODS] & ~bit
    elif 0xB0 <= c < 0xD0:
        b[0x5A], b[0x74] = 1, 3
        for k in (0, 1):
            b[0x75 + k] = m.f8(0x14884 + 2 * (c - 0xB0) + k) if down else 0
    elif 0xA8 <= c < 0xAB:
        v = m.f8(0x1481C + c)
        b[0x5B], b[0x70] = 1, 2
        b[0x71] = b[0x71] | v if down else b[0x71] & ~v
    elif down:
        n = b[0x47]
        if n < 5:
            if c in [b[SLOTS + k] for k in range(n)]:
                return
            b[SLOTS + n] = c                        # no upper limit: 0x78 and above go out as they are
            b[0x47], b[0x58] = n + 1, 1
        elif c < 0x78:
            b[0x5C] = b[0x1380] = 1
            b[NK + (c >> 3)] |= bit
    else:
        n = b[0x47]
        if n:
            if b[SLOTS + n] == c:
                b[SLOTS + n], b[0x58], b[0x47] = 0, 1, n - 1
            else:
                for k in range(n):
                    if b[SLOTS + k] == c:
                        while k < n - 1:
                            b[SLOTS + k] = b[SLOTS + k + 1]
                            k += 1
                        b[SLOTS + k] = 0
                        b[0x47], b[0x58] = n - 1, 1
                        return                      # found in the slots: the N-key bit stays as it is
        if c < 0x78:
            b[0x5C] = b[0x1380] = 1
            b[NK + (c >> 3)] &= ~bit


@case(0x2176, setup=key_setup, trials=3000)
def report_key_case(m): report_key(m)


@case(0x2092, setup=lambda m, r: (pick(m, r, 0x57, 0, 1, 2), pick(m, r, 0x4D, 0, 1)))
def menu_release_timer_unused(m):
    if m.b[0x57]:
        m.b[0x57] -= 1
        if m.b[0x57] == 0:
            if m.b[0x4D] == 0:
                m.b[0x5A], m.b[0x75], m.b[0x76] = 1, 0, 0
            else:
                m.call(0x10764, 10)


# ------------------------------------------------------------ macros
def mac_addr(m, n):
    o = m.w[0xA000 + 4 * n] if n < 0x300 else 0
    return o


def macro_setup(m, r):
    b = m.b
    b[0x67], b[0x64] = r.choice([1, 1, 1, 0]), r.choice([0, 1, 2, 3, 4])
    m.w[0xA4] = r.choice([0, 9, 10])
    m.w[0xA8] = r.choice([0, 1, 10])
    b[0x6A], b[0x6B] = r.choice([0, 1]), r.choice([0, 1])
    b[0x63] = r.randrange(8)
    m.w[0xA000 + 4 * b[0x63]] = r.randrange(0x40, 0x800, 4)
    m.w[0x88] = 0xA100
    m.h[0x84] = r.randrange(0, 40, 2)
    m.h[0x86] = r.choice([m.h[0x84] + 2, m.h[0x84] + 4, 3])
    m.b[0xA100 + 4 * m.h[0x84] + 3] = r.choice([0x90, 0x10, 0x20, 0x30, 0xB0, 0xB0, 0x30, 0xF0, 0])
    b[0x72], b[0x73], b[0x69] = r.choice([0, 1, 5]), r.choice([1, 2, 6]), r.choice([0, 1])


@case(0x22F6, run=[0x2176], setup=macro_setup, trials=1500)
def macro_step(m):
    """one entry is 8 bytes: x, x, value, kind<<4 | pressed<<7, then the time to the next one in ms"""
    b, w = m.b, m.w
    if not b[0x67]:
        return
    w[0xA4] += 1
    if w[0xA4] < w[0xA8]:
        return
    if b[0x64] == 4:                                # held mode: goes on only with a fresh press or release mark
        if b[0x6A] != 1 and b[0x6B] != 1:
            return
        b[0x6A] = b[0x6B] = 0
    w[0xA4] = 0
    e = w[0x88] + 4 * m.h[0x84]
    w[0xA8] = m.rd(e + 4, 4) & 0xFFFFFFF
    kind, v = m.rd(e + 3), m.rd(e + 2)
    down = kind >> 7
    if kind & 0x70 == 0x10:
        b[0x59] = 1
        b[0x8D] = b[0x8D] | v if down else b[0x8D] & ~v
    elif kind & 0x70 == 0x20:
        b[0x90] = v
    elif kind & 0x70 == 0x30:
        b[0x46], b[0x49] = v, down
        report_key(m)
    m.h[0x84] += 2
    if m.h[0x84] < m.h[0x86]:
        return
    if b[0x64] == 0:
        b[0x67] = 0
        m.call(0x20C6)
        return
    if b[0x64] in (1, 3):
        b[0x72] += 1
        if b[0x72] >= b[0x73] and (b[0x64] == 1 or b[0x69]):
            if b[0x64] == 3:
                b[0x69] = 0
            b[0x67] = 0
            m.call(0x20C6)
            return
    w[0xA4], w[0xA8], m.h[0x84] = 0, 10, 0
    o = w[0xA000 + 4 * b[0x63]]
    m.h[0x86], w[0x88] = m.h[0xA000 + o], 0xA008 + o


def play_setup(m, r):
    b = m.b
    b[0x41], b[0x61], b[0x62], b[0x5F] = r.choice([0, 3, 3, 3]), r.choice([0, 1]), r.choice([0, 1]), r.randrange(4)
    b[0x5E], b[0x66] = r.randrange(0, 120, 2), r.randrange(9)
    if r.random() < .3:
        b[0x8800 + 0x40 * b[0x5F] + b[0x5E]] = 0
    m.w[0x88] = 0x9000


@case(0x2440, run=[0x2176], setup=play_setup, trials=600)
def play_back(m):
    """every fourth scan: the keyboard's own recording ([0x61]) or a kind-7 "three keys" tap ([0x62])"""
    b = m.b
    b[0x41] += 1
    if b[0x41] <= 3:
        return
    b[0x41] = 0
    if b[0x61] == 1:
        p = 0x8800 + 0x40 * b[0x5F]
        i = b[0x5E]
        if m.f8(p + i) == 0:
            b[0x61] = 0
            return
        b[0x46], b[0x49] = m.f8(p + i), m.f8(p + (i + 1 & 255))
        b[0x5E] = i + 2
        report_key(m)
    elif b[0x62]:
        b[0x66] += 1
        if b[0x66] & 1:
            m.call(0x20C6)
        else:
            b[0x49], b[0x46] = 1, m.rd(m.w[0x88] + (b[0x66] >> 1))
            report_key(m)
        if b[0x66] >= 7:
            b[0x62] = 0


@case(0x2708, setup=lambda m, r: (pick(m, r, 0x153, 0, 1), pick(m, r, 0x60, 1, 1, 0, 2), pick(m, r, 0x5F, 0, 1, 2, 3, 4, 5)), ins={0x1EAE: (1, 0x78)}, trials=120)
def record_switch(m):
    b = m.b
    if b[0x153] == 0:
        b[0x5E], b[0x153], m.b[0x168] = 0, 1, 0
        m.b[0x169] = 0
        for k in range(120):
            b[0x1390 + k] = 0
    else:
        b[0x153] = 0
        if b[0x60] == 1:
            b[0x60] = 0
            if b[0x5F] < 5:                         # always slot 0, whatever slot is chosen
                m.call(0x1EAE, 0x8800, bytes(b[0x1390 + k] for k in range(120)), 0, 120)


# ------------------------------------------------------------ the user's key map
MAGIC = 0x55AA0000


def map_setup(m, r):
    b = m.b
    b[0x45] = r.randrange(120)
    b[0xB7], b[0x48], b[0xD8], b[0x49] = (r.choice([0, 1]) for _ in range(4))
    b[0x50] = b[0x45] if r.random() < .3 else 6
    for p in (0x963C, 0xAE3C):
        m.w[p] = MAGIC if r.random() < .93 else 0xFFFFFFFF
    i = m.f8(POS + b[0x45])
    for p in (0x9400, 0xAC00):
        k = r.randrange(9)
        m.b[p + 4 * i] = k
        if k in (1, 5):
            m.b[p + 4 * i + 1] = r.choice([1, 2, 3, 0])
        if k == 2 and r.random() < .3:
            m.b[p + 4 * i + 2] = 0
        if k == 6:
            n = m.b[p + 4 * i + 1] = r.randrange(16)
            m.b[p + 4 * i + 2] = r.randrange(5)
            m.w[0xA000 + 4 * n] = r.randrange(0x40, 0x800, 4)
    b[0x67], b[0x64], b[0x65] = r.choice([0, 1]), r.randrange(5), r.randrange(5)


@case(0x24DE, setup=map_setup, ret=32, trials=4000)
def map_key(m):
    """returns 1: go on with the code already in [0x46]; 0: done here"""
    b, w = m.b, m.w
    pos, down = b[0x45], b[0x49]
    second = b[0x48] if b[0xB7] == 0 else b[0xD8]
    page = 0xAC00 if second and not (b[0x50] == pos and not down) else 0x9400
    if w[page + 0x23C] != MAGIC:
        return 1
    e = page + 4 * m.f8(POS + pos)
    kind, x, y, z = (m.f8(e + k) for k in range(4))
    if kind == 0:
        return 1
    if kind == 1:
        b[0x59] = 1
        if x == 1:
            b[0x8D] = b[0x8D] | y & 31 if down else b[0x8D] & ~(y & 31)
        elif x == 3 and down:
            b[0x90] = y
    elif kind == 2:
        b[MODS] = b[MODS] | x if down else b[MODS] & ~x
        b[0x58], b[0x46] = 1, y
        if y:
            return 1                                # the usage goes on through the rest of the key path
        # usage 0: falls into the consumer branch and rewrites its bytes with what they were
    elif kind == 3:
        b[0x5A] = 1
        b[0x75], b[0x76] = (x, y) if down else (0, 0)
    elif kind == 4:
        b[0x5B], b[0x71] = 1, x if down == 1 else 0
    elif kind == 5:
        if x == 2 and down == 1:
            b[0x5D], b[0x80], b[0x81], b[0x82], b[0x83] = 1, 5, 0, y, 0
        b[0x46] = 0
    elif kind == 6:
        if not down:
            if b[0x64] == 3 and b[0x67]:            # any kind-6 key coming up counts, not only the one that started it
                b[0x69] = 1
                return 0
            if b[0x64] == 4 and b[0x67]:
                w[0xA4], w[0xA8], b[0x6B] = 0, 1, 1
                return 0
        else:
            if b[0x67]:
                m.call(0x20C6)
                if b[0x64] == 2:                    # a toggled macro: any kind-6 key stops it
                    b[0x67] = 0
                    return 0
                b[0x46] = 0
            b[0x63], b[0x64], b[0x72], b[0x73], b[0x66], b[0x67] = x, y, 0, z, 0, 1
            w[0xA4], w[0xA8] = 0, 1
            if b[0x65] != y:
                b[0x65] = y
                m.h[0x84] = 0
            if y != 4:
                m.h[0x84] = 0
            o = w[0xA000 + 4 * x]
            m.h[0x86], w[0x88] = m.h[0xA000 + o], 0xA008 + o
            if y == 4:
                b[0x6A] = 1
                return 0
        b[0x46] = 0
    elif kind == 7:
        if down:
            b[0x62], b[0x41], b[0x66], b[0x45] = 1, 0, 1, 0
            w[0x88] = e
        b[0x46] = 0
    return 0


# ------------------------------------------------------------ Fn table and function codes
@case(0x2FC6, setup=lambda m, r: m.b.__setitem__(0x46, m.f8(FN + 2 * r.randrange(35)) if r.random() < .8 else r.randrange(256)), ret=8, trials=200)
def fn_index(m): return fn_find(m)


def fn_find(m):
    return next((k for k in range(35) if m.f8(FN + 2 * k) == m.b[0x46]), 0xFF)


FNT = {0: 0x1477C, 1: 0x147C2, 2: 0x14808, 3: 0x1483E}


@case(0x2FEA, run=[0x2FC6], setup=lambda m, r: (m.b.__setitem__(0x46, m.f8(FN + 2 * r.randrange(35)) if r.random() < .9 else r.randrange(256)), pick(m, r, 0x4C, 0, 1, 2, 3, 4), pick(m, r, 0x49, 0, 1), pick(m, r, 0x48, 0, 1)), trials=600)
def fn_layer(m):
    """[0x91..]: one bit per Fn pair that went down with Fn, so the release sends the same code"""
    b = m.b
    k = fn_find(m)
    if k == 0xFF:
        return
    bit, a = m.f8(BIT + (k & 7)), 0x91 + (k >> 3)
    use = b[0x48] if b[0x49] else b[a] & bit
    if b[0x4C] in FNT:
        b[0x46] = m.f8(FNT[b[0x4C]] + 2 * k + (1 if use else 0))
    if use:
        b[a] = b[a] | bit if b[0x49] else b[a] & ~bit


SAVE = 0xDEEE


def fun_setup(m, r):
    b = m.b
    b[0x46] = r.choice([0xF0, 0xF1, 0xF7, 0xD1, 0xD3, 0xDA, 0xD0, 0xD8, 0xE9, 0xD6, 0xD7, 0xD4, 0xD5, 0xF2, 0xE8, 0xDC, 0xDD, 0xDE, 0x9F, 0xDB, 1, 2, 3, 0xAE, 0xAF, 0xD0, r.randrange(256)])
    b[0x49], b[0x60], b[0x48], b[0x5E] = r.choice([0, 1, 1, 1]), r.choice([0, 0, 0, 1]), r.choice([0, 1]), r.choice([0, 0x76, 0x78, 0x77])
    b[0x4B], b[0x4A], b[0x4C], b[0x4F] = r.randrange(2), r.randrange(2), r.randrange(4), r.randrange(8)
    b[0x188], b[0x189], b[0x18E], b[0x18C] = r.randrange(6), r.randrange(9), r.choice([0, 7, 8]), r.randrange(7)
    b[0x146], b[0x144], b[0x14E] = r.choice([0, 0x12, 0x13, 0x14]), r.randrange(10), r.choice([7, 8])
    b[0x145], b[0x153], b[0x15A], b[0x159] = r.choice([0x12, 0x12, 5]), r.randrange(2), r.randrange(9), r.randrange(2)
    b[0x157], b[0x155], b[0x163], b[0x17C] = r.randrange(7), r.randrange(7), r.randrange(2), r.randrange(3)


@case(0x2798, setup=fun_setup, ins={0x1EAE: (1, 0x7E)}, trials=6000)
def function_key(m):
    b = m.b
    down, call = b[0x49], m.call
    if b[0x60] and b[0x48] == 0:                    # recording
        if b[0x46] == 0xAF:
            return
        i = b[0x5E]
        if i > 0x77:
            b[0x46] = 0
            return call(0xE04A, 7) and None
        b[0x1390 + i], b[0x1390 + (i + 1 & 255)] = b[0x46], down
        b[0x5E] = i + 2
        b[0x46] = 0
    c = b[0x46]

    def level(a, up):
        b[0x46] = 0
        if not down:
            return
        lim = 5 if up else 0
        ok = b[a] < 5 if up else b[a] != 0
        if ok:
            b[a] += 1 if up else -1
            if a == 0x157:
                b[0x148] = 1
            else:
                call(0xB000)
            call(SAVE)
        if not ok or b[a] == lim:
            call(0xE04A, 7)                         # three blinks at the end of the range

    def profile(n):
        b[0x46] = 0
        if down and not (b[0x15A] == n and b[0x145] == 0x12):
            b[0x15A], b[0x145], b[0x146] = n, 0, 0x14
            call(0xD998), call(0xD9AC), call(SAVE)
    if c == 0xAE:
        b[0x46] = 0
        if down:
            b[0x4B] = 0 if b[0x4B] else 1
    elif c in (1, 2, 3):                            # screen menu keys
        b[0x46] = 0
        call(0x10764, {1: (10, 8), 2: (11, 9), 3: (13, 12)}[c][1 if down else 0])
    elif c == 0xF0:                                 # second light: next effect
        b[0x46] = 0
        if down:
            b[0x188] = 0 if b[0x188] + 1 > 4 else b[0x188] + 1
            b[0x18C], b[0x18A] = 5, 3
            for f in (0xE070, 0xE936, 0xE35E, 0xE3A4, SAVE):
                call(f)
    elif c == 0xF1:
        b[0x46] = 0
        if down:
            b[0x189] = 0 if b[0x189] + 1 > b[0x18E] else b[0x189] + 1
            for f in (0xE35E, 0xE3A4, SAVE):
                call(f)
    elif c == 0xF7:                                 # swap the F8.. pairs
        b[0x46] = 0
        if down:
            b[0x4A] = 0 if b[0x4A] else 1
    elif c == 0xD1:                                 # Win lock, layers 0 and 2 only
        b[0x46] = 0
        if down and b[0x4C] in (0, 2):
            b[0x4F] ^= 1 << b[0x4C]
        call(SAVE)
    elif c == 0xD3:                                 # next effect
        b[0x46] = 0
        if down:
            b[0x146] = 0 if b[0x146] + 1 > 0x13 else b[0x146] + 1
            b[0x155], b[0x157] = 5, 3
            call(0xB000)
            b[0x148], b[0x159], b[0x153] = 1, 0, 0
            call(0xD998), call(0xD9AC), call(SAVE)
    elif c == 0xDA:                                 # next colour
        b[0x46] = 0
        if down:
            b[0x144] = 0 if b[0x144] + 1 > b[0x14E] else b[0x144] + 1
            call(0xD9AC), call(SAVE)
    elif c == 0xD0:                                 # paint a profile, second press saves
        b[0x46] = 0
        if down and b[0x145] == 0x12:
            if b[0x153] == 0:
                b[0x153] = 1
                for k in range(126):
                    b[0x160E + k] = 0xFF
            else:
                b[0x153] = 0
                n = b[0x15A]
                if b[0x144] > 7 and 1 <= n <= 7:
                    o = 0x180 + 0x80 * n
                    call(0x1EAE, 0x8000 + (o & 0x400), bytes(b[0x160E + k] for k in range(126)), o & 0x3FF, 0x7E)
    elif c == 0xD8:
        b[0x46] = 0
        if down:
            b[0x159] = 0 if b[0x159] == 1 else 1
    elif c == 0xE9:                                 # play the recording
        b[0x46] = 0
        if down:
            b[0x61], b[0x5E] = 1, 0
    elif c in (0xD6, 0xD7):
        level(0x157, c == 0xD6)
    elif c in (0xD4, 0xD5):
        level(0x155, c == 0xD4)
    elif c == 0xF2:
        b[0x46] = 0
        if down:
            b[0x18C] = b[0x18C] + 1 if b[0x18C] < 5 else 0
            call(0xE3A4), call(SAVE)
    elif c == 0xE8:                                 # recorder
        b[0x46] = 0
        if down:
            call(0x2708)
    elif c in (0xDC, 0xDD, 0xDE):
        profile(c - 0xDB)
    elif c == 0x9F:
        if down:
            b[0x163] = 0 if b[0x163] else 1
        b[0x46] = 0
    elif c == 0xDB:                                 # screen on and off
        b[0x46] = 0
        if down:
            b[0x17C] = 1 if b[0x17C] == 0 else 0
            call(0x7AA4 if b[0x17C] else 0x7A90)


def mode_setup(m, r):
    b = m.b
    b[0x46] = r.choice([0xD2, 0xDF, 0x98, 0x98, 0xF6, 0xEA, 0xEB, 0xEC, 0xF5, 0xF5, 0xEF, r.randrange(256)])
    b[0x49], b[0x1D9], b[9], b[0x48], b[0x4D], b[0xDE], b[0x1DA] = r.choice([0, 1, 1]), r.choice([13, 1, 1, 5]), r.randrange(2), r.randrange(2), r.randrange(2), r.randrange(3), r.randrange(2)
    if r.random() < .5:
        m.h[0x6E] = 0


@case(0x2CD8, setup=mode_setup, ret=8, trials=2500)
def mode_key(m):
    """returns 0 if the code was one of these"""
    b, call = m.b, m.call
    c, down = b[0x46], b[0x49]
    if down and c != 0xDF and b[0x1D9] == 13:       # any key leaves the screen saver
        call(0x1078A, 0x19)
        b[0x1D9] = 1
        call(0x10148)
    if c in (0xD2, 0xDF, 0xEF) or c in (0xF6, 0xEA, 0xEB, 0xEC):
        if not down:
            m.h[0x6E] = 0
        elif c == 0xD2 and b[9]:                    # reset, asked for twice within 3 s
            b[9] = 0
            call(0x1DC0), call(0xB086)
        elif c in (0xD2, 0xDF, 0xEF):
            m.h[0x6E] = 30
        else:
            b[0xEB] = 0
            m.h[0x6E] = 30
            if c == 0xF6:
                b[0xDE] = 2
            else:
                b[0xDE], b[0xDF] = 1, {0xEA: 1, 0xEB: 2, 0xEC: 4}[c]
            call(SAVE), call(0xD0A), call(0x4A90 if c == 0xF6 else 0x4A9E)
            m.h[0x6E], b[0xF5], b[0xE0] = 30, 2, 0
            call(0x4B28)
            b[0x12EC] = 0
            if b[0x1D9] == 1:
                call(0xF092, 10 if c == 0xF6 else 11)
            call(0x49F8)
        return 0
    if c == 0x98:
        if b[0x48] == 0:
            if b[0x4D] == 0:
                b[0x5A], b[0x75], b[0x76] = 1, 0xE2 if down else 0, 0
            else:
                call(0x10764, 12 if down else 13)
        elif down:
            b[0x4D] = 1 if b[0x4D] == 0 else 0
            call(SAVE), call(0xE04A, 0)
        return 0
    if c == 0xF5:
        if not down:
            m.h[0x6E] = 0
        else:
            b[0x1E0] = b[0xE1] = b[0xE0] = b[0x1E4] = 0
            if b[0xDE] == 0:
                call(0x12640)
            else:                                   # connection chooser
                b[0x1EA], b[0x1EB], b[0x1EC], b[0x1D9], b[0x1DB] = b[0x1D9], b[0x1DB], 1, 8, 1
                call(0xF092, 0x48)
                m.w[0x1C0] = 0x2170FC if b[0x1DA] else 0x10D044
                call(0xF092, 0x65)
                b[0x1E0] = 0
                call(0xF092, 0x39), call(0x10764, 12)
        return 0
    return 1


SWAP = {0xE3: 0xE2, 0xE2: 0xE3, 0xE6: 0xE7, 0xE7: 0xE6, 0x65: 0xE6}
COMBO = {0x92: (0x2B, 4), 0x96: (0x29, 4), 0x93: (8, 8), 0x94: (0x2B, 8), 0x95: (0x14, 8), 0x97: (8, 8), 0x99: (0x52, 1)}


def post_setup(m, r):
    b = m.b
    b[0x46] = r.choice([0, 0xE3, 0xE7, 0x65, 0xE2, 0xE6, 0xF8, 0xFB, 0xFF, 0x2B, 0x3D, 0xAF, 0xAF, 0x9A, 4, 4, *COMBO])
    b[0x4C], b[0x4F], b[0x49], b[0x40], b[0x4A] = r.randrange(4), r.choice([0, 1, 4, 5]), r.choice([0, 1]), r.choice([0, 0, 1]), r.randrange(2)
    b[0xB5], b[0xB1], b[0x4E], b[0xB7], b[0xD8], b[0x4B] = r.choice([0, 0, 0x40]), r.choice([0, 0x20, 0x40]), r.randrange(2), r.randrange(2), r.randrange(2), r.choice([0, 0, 1])
    b[0x145], b[0x153] = r.choice([0x12, 5]), r.randrange(3)


@case(0x318E, setup=post_setup, stubret={0x2CD8: lambda r, m: int(r % 8 != 0), 0x24DE: lambda r, m: int(r % 4 != 0)}, trials=5000)
def key_event(m):
    b, call = m.b, m.call
    call(0x4380)
    if b[0x46] == 0:
        return
    call(0x2FEA)
    if call(0x2CD8) == 0:
        return
    call(0x2798)
    if b[0x46] == 0:
        return
    if b[0x4F] >> b[0x4C] & 1 and b[0x49] and b[0x46] in (0xE3, 0xE7, 0x65):
        return                                      # Win lock: before the key map, so a remapped Win key is locked too
    if b[0x4C] == 1 or b[0x40]:
        b[0x46] = SWAP.get(b[0x46], b[0x46])
    if b[0x46] >= 0xF8:
        b[0x46] = m.f8(0x14874 + 2 * (b[0x46] & 7) + (1 if b[0x4A] else 0))
    if b[0x46] in (0xE2, 0xE6):
        b[0x4E] = 1 if b[0x49] else 0
    if not b[0xB5] & 0x40 and call(0x24DE) == 0:
        return
    c = b[0x46]
    if b[0xB1] & 0x20 and c == 0x2B and b[0x4E]:    # Alt+Tab blocked
        b[0x46] = 0
        return
    if b[0xB1] & 0x40 and c == 0x3D and b[0x4E]:    # Alt+F4 blocked
        b[0x46] = 0
        return
    if c in COMBO:
        b[0x46], bit = COMBO[c]
        b[MODS] = b[MODS] | bit if b[0x49] else b[MODS] & ~bit
    elif c == 0x9A:
        b[0x46] = 0
        if b[0x49]:
            b[0x6C] = 255
        return
    elif c == 0xAF:                                 # Fn, also when it comes from the key map
        b[0x48] = 0
        if b[0x49] != 1:
            b[0x50] = 6
            call(0x20C6)
            return
        b[0x48], b[0x50] = 1, b[0x45]
        if b[0xB7]:
            b[0xD8] = 0 if b[0xD8] else 1
        return
    elif b[0x145] == 0x12 and b[0x153] == 1:
        return                                      # painting: keys type nothing
    call(0x2176 if b[0x4B] == 0 else 0x20C6)


# ------------------------------------------------------------ key press effects
CR, CC = 0x14A7D, 0x14A7E
LED = 0x14B6D
ROWS = 0x15C3, 0x15D2, 0x15E1, 0x15F0


def fx_setup(m, r):
    b = m.b
    b[0x145], b[0x49], b[0x144] = r.choice([7, 8, 9, 15, 0x12, 0x12, 0x13, 3]), r.choice([0, 1]), r.choice([8, 255, 3, 7, 0])
    b[0x140F], b[0x153], b[0x48], b[0x45] = r.randrange(2), r.choice([1, 1, 0]), r.choice([0, 0, 1]), r.randrange(120)
    for a in range(0x15C3, 0x15FF):
        if r.random() < .8:
            b[a] = 0
    for a in range(0x160E, 0x160E + 126):
        b[a] = r.choice([255, 3, 7, 6])


@case(0x33D0, setup=fx_setup, trials=2000)
def key_effect(m):
    b = m.b
    col, row = m.f8(CR + 2 * b[0x45]), m.f8(CC + 2 * b[0x45])
    fx, down = b[0x145], b[0x49]
    led = m.f8(LED + row + 8 * col)

    def colour(*a):
        if b[0x144] == 8 or b[0x144] == 0xFF and b[0x140F] == 1:
            m.call(0xBB06, *a)

    def light(rows):
        for c in range(15):
            v = 0
            for t in rows:
                v |= b[t + c]
            for k in range(6):
                if v >> k & 1:
                    b[0x1C88 + m.f8(LED + k + 8 * c)] = 0xFF
                    colour(None)
    bit = m.f8(BIT + row) if row < 200 else 0
    if fx in (7, 9):
        b[0x170A + led] = (0x3F if down else 0x3E) if fx == 7 else (0 if down else 1)
        if bool(down) == (fx == 7):
            colour(led)
        b[0x1C88 + led] = m.f8(0x14DA2 + b[0x170A + led])
    elif fx == 8 and down:                          # ripple left and right
        b[0x15C3 + col] |= bit
        b[0x15D2 + col] |= bit
        for k in range(1, 15):
            b[0x15C2 + k] |= b[0x15C3 + k]
            b[0x15E1 - k] |= b[0x15E0 - k]
        light(ROWS[:2])
    elif fx == 15 and down:
        for t in ROWS:
            b[t + col] = bit
        light(ROWS)
    elif fx == 0x13 and down:
        b[0x15C3 + col] = b[0x15D2 + col] = 0x3F
        light(ROWS[:2])
    elif fx == 0x12 and not down and b[0x153] == 1 and b[0x48] == 0:
        a = 0x160E + led                            # painting a profile
        if b[0x144] < 8:
            b[a] = b[0x144] if b[a] == 0xFF else 0xFF
        else:
            b[a] = 0 if b[a] == 0xFF else b[a] + 1
            if b[a] > 7:
                b[a] = 0xFF
        b[0x147] = 1


# ------------------------------------------------------------ scan and debounce
@case(0x36B2, setup=lambda m, r: (m.b.__setitem__(0x43, r.randrange(15)), m.w.__setitem__(0x7C, r.randrange(256)), m.w.__setitem__(0x78, r.randrange(256))), trials=300)
def column_changed(m):
    for k in range(8):
        m.b[0x44] = k
        if m.w[0x7C] & 1:
            m.b[0x45] = m.b[0x43] * 8 + k
            m.b[0x49] = m.w[0x78] & 1
            m.b[0x46] = m.f8(DEF + m.b[0x45])
            if m.b[0x46] != 0x98:
                m.call(0x33D0)
            m.call(0x318E)
        m.w[0x78] >>= 1
        m.w[0x7C] >>= 1
    m.b[0x44] = 8


def scan_setup(m, r):
    b = m.b
    b[0x42], b[0x68], b[0x51] = r.choice([1, 1, 0]), r.randrange(2), r.randrange(7)
    for k in range(15):
        b[0x1362 + k] = b[0x1353 + k] if r.random() < .7 else r.randrange(64)
        b[0x1371 + k] = b[0x1362 + k] if r.random() < .4 else r.randrange(64)
        b[0x1344 + k] = r.choice([0, 0, 1, 2, 5, 9, 13])


@case(0x3704, setup=scan_setup, trials=500)
def debounce(m):
    """a column must stay unchanged for 2, 3, 7, 10 or 14 scans, counted from the last change"""
    b, w = m.b, m.w
    if b[0x42]:
        for c in range(15):
            if b[0x1353 + c] != b[0x1362 + c]:
                b[0x1362 + c], b[0x1344 + c] = b[0x1353 + c], 1
            if b[0x1344 + c]:
                b[0x1344 + c] += 1
                if b[0x1344 + c] >= {1: 2, 3: 7, 4: 10, 5: 14}.get(b[0x51], 3):
                    b[0x1344 + c] = 0
                    w[0x7C] = b[0x1371 + c] ^ b[0x1362 + c]
                    if w[0x7C]:
                        b[0x43], w[0x78] = c, b[0x1362 + c]
                        b[0x1371 + c] = b[0x1362 + c]
                        m.call(0x36B2)
        m.call(0x2440)
        b[0x42] = 0
    if b[0x68]:
        b[0x68] = 0
        m.call(0x22F6)


COLS = [(P0, 4), (P0, 5), (P2, 0), (P2, 1), (P2, 2), (P2, 3), (P0, 6), (P0, 7), (P2, 4), (P2, 5), (P2, 6), (P2, 7), (P2, 14), (P2, 8), (P2, 9)]
ROWPINS = [(P1, 14), (P1, 15), (P1, 19), (P3, 19), (P0, 19), (P0, 18)]


@case(0x379E, setup=lambda m, r: m.b.__setitem__(0x17E, r.randrange(17)), trials=100)
def column_up(m):
    if m.b[0x17E] < 15:
        hi(m, *COLS[m.b[0x17E]])


def cols(m, o, how):
    for p, v in ((P0, 0xF0), (P1, 0), (P2, 0x43FF), (P3, 0)):
        how(m, p + o, v)


@case(0x3854)
def columns_low(m): cols(m, 0x28, lambda m, a, v: m.io(a, v))


@case(0x39B0)
def columns_high(m): cols(m, 0x24, lambda m, a, v: m.io(a, v))


@case(0x386C)
def columns_out(m): cols(m, 4, lambda m, a, v: m.ioset(a, v))


@case(0x393C)
def columns_in(m): cols(m, 4, lambda m, a, v: m.ioclr(a, v))


@case(0x388E, ret=8, io={p: (lambda q: lambda k, s: dice(s, k, q))(p) for p in (P0, P1, P3)}, trials=100)
def read_column(m):
    m.call(0x386C), m.call(0x3854), m.call(0x379E), m.call(0x7FD6, 8)
    return sum((m.io(p) >> n & 1) << k for k, (p, n) in enumerate(ROWPINS))


@case(0x38E8, setup=lambda m, r: m.b.__setitem__(0x44, r.randrange(8)))
def old_row_select(m):
    if m.b[0x44] < 6:
        lo(m, *[(P0, 11), (P0, 10), (P1, 2), (P1, 1), (P1, 0), (P1, 11)][m.b[0x44]])


@case(0x2018, setup=lambda m, r: (pick(m, r, 0x52, 0, 1, 2, 3), pick(m, r, 0x53, 0, 1, 2, 3), pick(m, r, 0x54, 0, 1, 1, 2), pick(m, r, 0x55, 0, 1)), io={P1: lambda k, s: (dice(s) & 3) << 16}, trials=400)
def charger_pins(m):
    """P1.17 cable, P1.16 battery full; both stable for 100 passes"""
    b = m.b
    v = m.io(P1) >> 17 & 1
    v |= (m.io(P1) >> 16 & 1) << 1
    if b[0x52] != v:
        b[0x54], b[0x52] = 100, v
        return
    if b[0x54]:
        b[0x54] -= 1
        if b[0x54] == 0 and b[0x53] != v:
            b[0x53] = v
            b[0x55] = v & 1
            if not v & 1:
                b[0x56] = 0
            m.call(0x10764, 6)
            if v == 3:
                b[0x56] = 1
                m.call(0x10764, 6)


# ------------------------------------------------------------ configuration packets over USB, 64 bytes at 0x1300
def flag_setup(m, r): m.b[0x3C], m.b[0xB5] = r.choice([0, 1, 2, 3, 3]), r.choice([0, 0x10, 0x11, 0x50])


@case(0x3B12, setup=flag_setup)
def st4(m):
    if m.w[0x3C] & 1:
        m.w[0x3C] &= ~1
        m.b[0xB0] = 3


OPC = [5, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x20, 0x22, 0x23, 0x26, 0x27, 0x28, 0x38, 0x72, 0xAB, 0xE0, 0xF0, 0xF1, 0xF2, 0xF3, 0xF5, 0xF6]
ERASE = {0x11: 0x9400, 0x13: 0x9800, 0x17: 0x9000, 0x23: 0x9C00, 0x27: 0xAC00}


@case(0x3E8A, args=[lambda r: r.choice(OPC + [r.randrange(256)])], ret=8, trials=300)
def opcode_ok(m, op): return accept(m, op)


def accept(m, op):
    if op not in OPC:
        return 0
    if op in ERASE:
        m.call(0x137E0, ERASE[op])                  # the page is gone before the first data packet
    if op == 0x18:
        m.b[0xB5] &= 0xBF
    elif op == 0x19:
        m.b[0xB5] |= 0x40                           # key map off until 0x18
    elif op == 0x20:
        m.b[0xB4] = 50
    elif op == 0xF0:
        m.call(SAVE)
        m.b[0xB8] = 0
    elif op == 0xF5:
        m.w[0x3C] &= 0xFFFFFFFD
        m.b[0xB4] = 50
    elif op == 0xF6:
        m.b[0x1304] = m.b[0xEC]
    return 1


@case(0x3E60, args=[lambda r: r.getrandbits(16), lambda r: r.getrandbits(16), lambda r: r.randrange(256)])
def set_transfer(m, a, n, st): m.w[0xC4], m.h[0xBC], m.b[0xB0] = a, n, st


@case(0x3E6A, args=[lambda r: r.randrange(0x40)], setup=lambda m, r: m.h.__setitem__(0x1308, r.choice([0, 1, 9, 0x30, 0x31, 300])), ret=8, trials=100)
def too_long(m, n):
    if m.h[0x1308] > n:
        m.b[0x3C] = m.b[0xB5] = 0
        return 1
    return 0


READS = {5: (0x8F80, 2), 0x10: (0x9400, 9), 0x12: (0x9800, 1), 0x14: (0xA000, 0x30), 0x16: (0x9000, 1), 0x22: (0x9C00, 9), 0x26: (0xAC00, 9)}
WRITES = {0x11: (0x9400, 9), 0x13: (0x9800, 1), 0x15: (0xA000, 0x31), 0x17: (0x9000, 1), 0x23: (0x9C00, 9), 0x27: (0xAC00, 9)}


def cmd_setup(m, r):
    b = m.b
    b[0x3C], b[0xB5] = r.choice([0, 1, 1, 2, 2, 2, 2, 2, 3]), r.choice([0x10, 0x11, 0x50, 0x51, 0x10, 0])
    b[0x1300], b[0x1301] = r.choice([4, 4, 4, 4, 5]), r.choice(OPC + [0x38, 0x72, 0xF5, 0x21, 0x99])
    m.h[0x1308] = r.choice([0, 1, 2, 9, 0x30, 0x31, 0x32, r.getrandbits(16)])


@case(0x3FD6, run=[0x3E60, 0x3E6A], setup=cmd_setup, stubret={0x3E8A: lambda r, m: r & 1}, trials=5000)
def state_command(m):
    b, w = m.b, m.w
    n = m.h[0x1308]
    op = b[0x1301]
    if w[0x3C] & 1:                                 # header arrived: answer it
        w[0x3C] &= ~1
        if b[0x1300] == 4 and m.call(0x3E8A, op):
            b[0x1303] = 1
            b[0xB5] |= 0x11
        else:
            b[0x1303] = 0xFF
            b[0xB5] = 0
        m.h[0xBE] = 0
        return
    if not w[0x3C] & 2 or not b[0xB5] & 0x10:
        return
    b[0xB5] &= 0xEF                                 # answer was read: start the transfer
    m.h[0xBE] = 0
    if op in READS or op in WRITES:
        a, lim = READS.get(op) or WRITES[op]
        if op in WRITES:
            w[0x3C] &= ~2
        if op in (0x13, 0x23):
            b[0xB2] = 0
        if n > lim:
            b[0x3C] = b[0xB5] = 0
        else:
            w[0xC4], m.h[0xBC], b[0xB0] = a, n + (op in READS), 1 if op in READS else 2
    elif op == 0x20:
        w[0x3C] &= ~2
        b[0xB0], b[0xB2], m.h[0xBC] = 2, 1, n
    elif op == 0x28:
        w[0x3C] &= ~2
        b[0xB0], m.h[0xBC] = 6, n
    elif op == 0xAB:
        w[0x3C] &= ~2
        b[0xB0] = 4
    elif op == 0xF5:
        b[0xB0], b[0xB3], b[0xB9], m.h[0xBC] = 1, 0, 1, n
    elif op in (0x38, 0x72):                        # 0x38 starts at address 0, over the keyboard's own pictures
        w[0x3C] &= ~2
        w[0xCC], w[0xD0], w[0xD4] = 0x740000 if op == 0x72 else 0, 0, n
        b[0xB0], b[0x30], m.h[0xBC] = 5, 0, n
        for f, *a in ((0x434A, 0x13), (0x13764,), (0x13782,), (0x60C0,), (0x386C,), (0x39B0,)):
            m.call(f, *a)
        b[0x1D9], b[0x1DB] = 14, 9 if op == 0x72 else 0
    else:
        b[0xB5] = b[0x3C] = 0
    w[0xC0] = w[0xC8] = 0


@case(0x3D28, setup=lambda m, r: (flag_setup(m, r), m.h.__setitem__(0xBC, r.choice([0, 1, 2, 9])), pick(m, r, 0xB9, 0, 1), m.w.__setitem__(0xC4, r.choice([0x9000, 0x9400, 0xA000])), m.w.__setitem__(0xC8, r.randrange(256))), trials=300)
def state_read(m):
    b, w = m.b, m.w
    if not w[0x3C] & 2:
        return
    w[0x3C] &= ~2
    m.h[0xBE] = 0
    if m.h[0xBC]:
        if b[0xB9] == 0:
            for k in range(0, 64, 4):
                v = m.rd(w[0xC4] + 4 * w[0xC8], 4)
                w[0x1300 + k] = v
                w[0xC0] += sum(v.to_bytes(4, 'little'))
                w[0xC8] += 1
        else:                                       # live colours: position, red, green, blue
            for k in range(16):
                p = k + (b[0xB3] << 4) & 255
                led = m.f8(0x15120 + p)
                for j, v in enumerate((p, b[0x179C + 2 * led], b[0x18C2 + 2 * led], b[0x19E8 + 2 * led])):
                    b[0x1300 + 4 * k + j] = v
            b[0xB3] += 1
    m.h[0xBC] -= 1
    if m.h[0xBC] == 0:
        b[0xB0] = 3


@case(0x3C22, setup=lambda m, r: (flag_setup(m, r), pick(m, r, 0xB2, 0, 0, 0, 1), m.h.__setitem__(0xBC, r.choice([1, 2, 9])), pick(m, r, 0x4C, 0, 1),
      m.w.__setitem__(0xC4, r.choice([0x9000, 0x9000, 0x9400, 0x9800, 0xA000])), m.w.__setitem__(0xC8, r.choice([0, 16, 0x100, 0xF0]))), ins={0x1FB0: (2, 64)}, trials=400)
def state_write(m):
    b, w = m.b, m.w
    b[0xB6] = 0
    if not w[0x3C] & 1:
        return
    w[0x3C] &= ~1
    m.h[0xBE] = 0
    if b[0xB2]:
        return
    a = w[0xC4] + 4 * w[0xC8]
    if a & 0x3FF == 0:
        m.call(0x137E0, a)
    m.call(0x1FB0, a, 16, bytes(b[0x1300 + k] for k in range(64)))
    if w[0xC4] == 0x9000:
        take_options(m)
    for k in range(64):                             # the sum is taken from flash, not from the packet
        w[0xC0] += m.rd(a + k)
    w[0xC8] += 16
    m.h[0xBC] -= 1
    if m.h[0xBC] == 0:
        b[0xB0] = 3
        if w[0xC4] == 0x9800:
            b[0x144] = 0xFF
            m.call(0x3B8E)
            b[0xB6] = 1


def take_options(m):
    b = m.b
    f = [m.f8(0x9000 + k) for k in range(9)]
    b[0xB1] = f[0] | f[0] >> 4 | f[1] << 4 | f[1] >> 3 | f[2] << 5 | f[2] >> 2 | f[3] << 6 | f[4] << 7
    b[0xB7], b[0xEE], b[0x51] = f[5], f[6], f[8]
    if b[0x4C] == 0:
        b[0x4F] = b[0x4F] & 0xFE | f[4] & 1
    m.call(0x4380)


@case(0x3B28, setup=lambda m, r: (flag_setup(m, r), pick(m, r, 0x1300, 4, 4, 1), pick(m, r, 0x1301, 2, 2, 3)), trials=200)
def state_end(m):
    """04 02 closes a transfer; the answer carries the 32-bit sum, reading it clears the state"""
    b, w = m.b, m.w
    if not w[0x3C] & 1:
        if w[0x3C] & 2 and b[0xB5] & 0x10:
            w[0xC0] = w[0xC4] = m.h[0xBE] = b[0xB5] = b[0x3C] = b[0xB0] = b[0xB9] = 0
        return
    w[0x3C] &= ~1
    if (b[0x1300], b[0x1301]) != (4, 2):
        b[0x1303] = 0xFF
        return
    b[0x1303] = 1
    w[0x1304] = w[0xC0]
    b[0xB5] |= 0x10
    m.call(0x7CDC)
    b[0xBA] = 2


@case(0x3B8E, setup=lambda m, r: (m.b.__setitem__(0x9800, r.choice([0, 1, 0x13, 0x14, 0x80, 0xFF])), m.b.__setitem__(0x980B, r.randrange(4))), trials=100)
def load_effect(m):
    b, f = m.b, lambda k: m.f8(0x9800 + k)
    e = b[0x1408] = f(0)
    if e < 0x14 or e == 0x80:
        b[0x144] = 0xFF
        for k in range(3):
            b[0x1409 + k] = f(1 + k)
        b[0x140F], b[0x155], b[0x1411], b[0x1412] = f(8), f(9), f(10), f(11)
        b[0x159] = b[0x1412] in (1, 2)
        b[0x146] = 0x14 if e in (0, 0x80) else e - 1
        b[0x1410] = b[0x155]
        m.call(0xB000), m.call(0xD9AC)
        b[0x157], b[0x148] = b[0x1411], 1
        m.call(0xB118)


@case(0x3A34, args=[0, 0, 0, 0], setup=lambda m, r: (pick(m, r, 0x30, 1, 1, 1, 0), pick(m, r, 0x1DB, 0, 9), m.h.__setitem__(0xBC, r.choice([1, 2, 9])),
      m.w.__setitem__(0xD0, r.choice([0, 1, 30])), m.w.__setitem__(0xD4, r.choice([0, 31, 200]))), trials=200)
def state_picture(m, *a):
    b, w = m.b, m.w
    if not b[0x30]:
        return
    b[0x30], m.h[0xBE] = 0, 0
    m.ioset(0x40058000, 0xC0)
    m.call(0x6ED0, w[0xCC], 0x20000298, 0x1000)
    w[0xCC] += 0x1000
    m.ioset(0x4001C000, 0xC0)
    w[0xD0] += 1
    if w[0xD0] == 1:
        m.call(0x7B4A, 0, 0, 0, 0x87, 0xF0)
        m.call(0x1301A, 0x19, 0x5F, None, 0xFFFF, 0, 24, 0)
        m.call(0x1301A, 0x49, 0x79, 0x3E0C, 0xFFFF, 0, 24, 0)
    if w[0xD4]:
        m.call(0x1305E, 0x31, 0x79, (w[0xD0] * 100 & 0xFFFFFFFF) // w[0xD4] & 255, 2, 0xFFFF, 0, 24)
    m.h[0xBC] -= 1
    if m.h[0xBC] == 0:
        m.call(SAVE)
        b[0xB0] = 3
        if b[0x1DB] == 9:
            m.call(0x10730)
        else:
            b[0x1D9] = 1
            m.call(0x10148)
        m.call(0x1368E)
    b[0x1298], b[0x1299], b[0x129A], b[0x31] = 1, 0x5A, 2, 1


@case(0x39DC, setup=lambda m, r: (flag_setup(m, r), pick(m, r, 0x1302, 0x5A, 0x5A, 0), m.h.__setitem__(0xBC, r.choice([1, 2]))), trials=120)
def state_clock(m):
    b = m.b
    if not m.w[0x3C] & 1:
        return
    m.w[0x3C] &= ~1
    m.h[0xBE] = 0
    if b[0x1302] == 0x5A:
        for k, a in enumerate((0x1C4, 0x1C5, 0x1C7, 0x1C8, 0x1C9, 0x1CA)):
            b[a] = b[0x1303 + k]
        m.call(0x7ECA)
        b[0x1D9] = 1
        m.call(0x10148)
    m.h[0xBC] -= 1
    if m.h[0xBC] == 0:
        b[0xB0] = 3


@case(0x42CE, setup=lambda m, r: (pick(m, r, 0xB0, 0, 1, 2, 3, 3, 4, 5, 6, 7, 255), pick(m, r, 0xB6, 0, 1)), trials=100)
def usb_state(m):
    s = m.b[0xB0]
    if s < 7:
        m.call((0x3FD6, 0x3D28, 0x3C22, 0x3B28, 0x3B12, 0x3A34, 0x39DC)[s])
        if s == 3 and m.b[0xB6] == 0:
            m.b[0xB8] = 0


PGM = 0x138FA


@case(0x1FB0, args=[lambda r: r.randrange(0x9000, 0xA000, 4), lambda r: r.randrange(1, 257), 0x20001300], ins={PGM: (2, lambda a: 4 * a[1])})
def program_words(m, a, n, p): m.call(PGM, a, n, bytes(m.rd(p + k) for k in range(4 * n)))


@case(0x1F56, args=[lambda r: r.randrange(0x9000, 0xA000), lambda r: r.randrange(1, 60), 0x20001300], setup=lambda m, r, a: a.__setitem__(1, min(a[1], 256 - (a[0] & 255))), ins={PGM: (2, 0x400)})
def patch_words(m, a, n, p):
    """no caller; the address is used both as a page (masked to 256 bytes) and as a word index"""
    page = a & 0xFF00                               # writes past the buffer if (a & 255) + n > 256
    d = [m.rd(page + 4 * k, 4) for k in range(256)] + [0] * 80
    for k in range(n):
        d[k + (a & 255)] = m.rd(p + 4 * k, 4)
    m.call(0x137E0, page)
    m.call(PGM, page, 0x100, b''.join(v.to_bytes(4, 'little') for v in d[:256]))
