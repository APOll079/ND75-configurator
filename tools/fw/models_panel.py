"""Models of the panel bus, text drawing, external flash, delays and the I2C
devices (clock chip, fuel gauge). See difftest.py.

Pins: panel CS P1.8, DC P3.14, reset P0.17, backlight P0.16; external flash CS
P0.13; I2C SCL P0.14, SDA P0.15 (bit-banged).
"""
from difftest import case, dice

P0, P1, P2, P3 = 0x40044000, 0x40046000, 0x40048000, 0x4004A000
MODE, HI, LO = 4, 0x24, 0x28                        # GPIO: direction, set, clear
SPI0, SPI1 = 0x4001C000, 0x40058000                 # panel, external flash
BUSY = lambda k, s: 0x10 if k % 3 < 2 else 0        # noqa: E731  status: busy twice, then done
U8 = lambda r: r.randrange(256)                     # noqa: E731
U16 = lambda r: r.randrange(65536)                  # noqa: E731
CMD, DATA, WIN, WAIT, US = 0x7808, 0x7800, 0x7AB8, 0x7FA4, 0x7FD6
RELOAD = (0x4001000C, 0x5AFA55AA)


def hi(m, port, pin): m.ioset(port + HI, 1 << pin)
def lo(m, port, pin): m.ioset(port + LO, 1 << pin)
def out(m, port, pin): m.ioset(port + MODE, 1 << pin)
def inp(m, port, pin): m.ioclr(port + MODE, 1 << pin)


@case(0x139EC, args=[U8], io={SPI0 + 0xC: BUSY}, ret=8)
def panel_byte(m, v):
    lo(m, P1, 8)
    m.io(SPI0 + 0x1C, v)
    while m.io(SPI0 + 0xC) & 0x10:
        pass
    r = m.io(SPI0 + 0x1C)
    hi(m, P1, 8)
    return r


@case(0x7800, args=[U8])
@case(0x12708, args=[U8])
@case(0x12710, run=[0x12708], args=[U8])
def panel_data(m, v): m.call(0x139EC, v)


@case(0x7808, args=[U8])
@case(0x12724, args=[U8])
def panel_command(m, v):
    lo(m, P3, 14)
    m.call(0x139EC if m.case.addr == 0x7808 else 0x12708, v)
    hi(m, P3, 14)


@case(0x12712, args=[U16])
def panel_pixel(m, v):
    m.call(0x12708, v >> 8)
    m.call(0x12708, v & 255)


@case(0x7822, args=[lambda r: r.randrange(5)])
def rotation(m, k):
    if k < 4:
        m.b[0x1AA], m.b[0x1AB] = ((0x34, 0x28), (0x28, 0x35), (0x35, 0x28), (0x28, 0x34))[k]
        lo(m, P1, 8)
        m.call(CMD, 0x36)
        m.call(DATA, (0, 0x60, 0xC0, 0xA0)[k])
        hi(m, P1, 8)


INIT = [(0x36, 0), (0x3A, 5), (0x21,), (0xB2, 5, 5, 0, 0x33, 0x33), (0xB7, 0x23), (0xBB, 0x22), (0xC0, 0x2C), (0xC2, 1),
        (0xC3, 0x13), (0xC4, 0x20), (0xC6, 0x0F), (0xD0, 0xA4, 0xA1), (0xD6, 0xA1),
        (0xE0, 0x70, 6, 12, 8, 9, 0x27, 0x2E, 0x34, 0x46, 0x37, 0x13, 0x13, 0x25, 0x2A),
        (0xE1, 0x70, 4, 8, 9, 7, 3, 0x2C, 0x42, 0x42, 0x38, 0x14, 0x14, 0x27, 0x2C), (0x21,), (0x29,)]


@case(0x78B8)
def panel_init(m):
    m.call(0x1397C)
    hi(m, P0, 17)
    m.call(WAIT, 20)
    out(m, P0, 17)
    lo(m, P0, 17)
    m.call(WAIT, 20)
    hi(m, P0, 17)
    m.call(WAIT, 150)
    out(m, P3, 14)
    lo(m, P1, 8)
    m.call(CMD, 0x11)
    m.call(WAIT, 150)
    for c, *d in INIT:
        m.call(CMD, c)
        for v in d:
            m.call(DATA, v)
    hi(m, P1, 8)
    m.call(0x7822, 0)


@case(0x7A90)
def backlight_on(m):
    out(m, P0, 16)
    hi(m, P0, 16)


@case(0x7AA4)
def backlight_off(m):
    out(m, P0, 16)
    lo(m, P0, 16)


@case(0x7AB8, args=[U8] * 4)
def panel_window(m, x0, y0, x1, y1):
    lo(m, P1, 8)
    for c, off, a, b in ((0x2A, 0x1AA, x0, x1), (0x2B, 0x1AB, y0, y1)):
        m.call(CMD, c)
        for v in (a, b):
            v += m.b[off]
            m.call(DATA, v >> 8 & 255)
            m.call(DATA, v & 255)
    m.call(CMD, 0x2C)
    hi(m, P1, 8)


@case(0x7B4A, args=[U16, lambda r: r.randrange(4), lambda r: r.randrange(4), lambda r: r.randrange(3, 9), lambda r: r.randrange(3, 9)])
def panel_fill(m, c, x0, y0, x1, y1):
    m.call(WIN, x0, y0, x1, y1)
    lo(m, P1, 8)
    for _ in range((y1 - y0 + 1) * (x1 - x0 + 1)):
        m.call(DATA, c >> 8)
        m.call(DATA, c & 255)
    hi(m, P1, 8)


@case(0x7BB0, args=[U8, U8, lambda r: r.randrange(1, 136), lambda r: r.randrange(1, 241), lambda r: r.getrandbits(23)],
      setup=lambda m, r: m.b.__setitem__(0x258, r.choice([1, 1, 0, 2])))
def blit(m, x, y, w, h, a):
    """external flash to panel by DMA; [0x258] is free, [0x259] the 50 ms give-up timer"""
    if m.b[0x258] != 1:
        return
    m.ioset(SPI0, 0xC0)
    m.ioset(SPI1, 0xC0)
    m.ioclr(SPI0 + 0x24, 2)
    m.io(SPI0 + 0x28, w * h * 2)
    m.io(SPI0 + 0x2C, w * h)
    m.call(WIN, x, y, x + w - 1, y + h - 1)
    lo(m, P0, 13)
    m.call(0x6D6C, a)
    lo(m, P1, 8)
    hi(m, P3, 14)
    m.io(SPI0 + 0x18, 0x3F)
    m.io(SPI1 + 0x18, 0x3F)
    m.b[0x258] = 0
    m.io(0xE000E280, 0x40)
    m.io(0xE000E100, 0x40)
    m.ioset(SPI0 + 0x10, 0x20)
    m.ioset(SPI0 + 0x24, 1)
    m.b[0x259] = 50


def blit_end(m):
    hi(m, P0, 13)
    hi(m, P1, 8)


@case(0x13A44, io={SPI0 + 0x14: lambda k, s: 0x20 if dice(s) & 1 else 0}, setup=None)
def blit_done_irq(m):
    if m.io(SPI0 + 0x14) & 0x20:
        m.ioset(SPI0 + 0x18, 0x20)
        m.b[0x258] = 1
        blit_end(m)
        m.io(0xE000E180, 0x40)
        m.b[0x259] = 0


@case(0x13A84, setup=lambda m, r: m.b.__setitem__(0x259, r.choice([0, 1, 2, 50])))
def blit_timeout(m):
    if m.b[0x259]:
        m.b[0x259] -= 1
        if m.b[0x259] == 0:
            m.b[0x258] = 1
            blit_end(m)


@case(0x7C66)
def panel_sleep(m):
    m.call(WAIT, 50)
    lo(m, P1, 8)
    m.call(CMD, 0x10)
    hi(m, P1, 8)
    lo(m, P0, 16)


@case(0x7C90, setup=lambda m, r: m.b.__setitem__(0x1E3, r.choice([0, 1])))
def panel_wake(m):
    lo(m, P1, 8)
    m.call(CMD, 0x11)
    hi(m, P1, 8)
    if m.b[0x1E3] == 0:
        hi(m, P0, 16)


def spi_init(m, base, clk, pins):
    m.ioset(0x4005E000, clk)
    m.io(base, m.io(base) & ~0xF00 | 0x700)         # 8 bits a frame
    for b in (8, 2, 4):
        m.ioclr(base, b)
    m.io(base + 0x20, 1)
    m.ioclr(base + 8, 0xFF)
    m.io(base + 4, 0)
    m.ioset(base, 0x40000)
    out(m, *pins)
    hi(m, *pins)
    if base == SPI1:
        m.ioset(base + 0x10, 4)
    m.ioset(base, 0xC0)
    m.ioset(base, 1)


@case(0x1397C)
def panel_spi_init(m): spi_init(m, SPI0, 0x1000, (P1, 8))


@case(0x8EA0)
def flash_spi_init(m): spi_init(m, SPI1, 0x2000, (P0, 13))


@case(0x6D14)
def flash_spi_init_thunk(m): m.call(0x8EA0)


# ------------------------------------------------------------ external flash
@case(0x6D1C, args=[U8], io={SPI1 + 0xC: BUSY}, ret=8)
@case(0x8F4C, args=[U8], io={SPI1 + 0xC: BUSY}, ret=8)
def flash_byte(m, v):
    m.io(SPI1 + 0x1C, v)
    while m.io(SPI1 + 0xC) & 0x10:
        pass
    return m.io(SPI1 + 0x1C)


X = 0x6D1C
A24 = lambda r: r.getrandbits(24)                   # noqa: E731


def addr3(m, a, fn=X):
    for s in (16, 8, 0):
        m.call(fn, a >> s & 255)


@case(0x6D2C)
def flash_id(m):
    lo(m, P0, 13)
    for v in (0x90, 0, 0, 0):
        m.call(X, v)
    m.b[0x1A8] = m.call(X, 0)
    m.b[0x1A9] = m.call(X, 0)
    hi(m, P0, 13)


@case(0x6D6C, args=[A24], io={SPI1 + 0xC: BUSY})
def flash_read_start(m, a):
    m.call(0x8F4C, 3)
    addr3(m, a, 0x8F4C)
    while m.io(SPI1 + 0xC) & 0x10:
        pass


@case(0x6D96, args=[A24, lambda r: r.choice([0, 1, 2, 7, 0xC0])])
def flash_read_small(m, a, n):
    lo(m, P0, 13)
    m.call(0x6D6C, a)
    for k in range(0, n, 2):
        m.b[0x1F75 + k] = m.call(X, k)
        m.b[0x1F76 + k] = m.call(X, k + 1)
    hi(m, P0, 13)


@case(0x6DD2, args=[A24])
def flash_erase_4k(m, a):
    lo(m, P0, 13)
    m.call(X, 6)
    hi(m, P0, 13)
    lo(m, P0, 13)
    m.call(X, 0x20)
    addr3(m, a)
    hi(m, P0, 13)


@case(0x6E18, setup=lambda m, r: (m.b.__setitem__(0x58, r.choice([0, 1])), m.b.__setitem__(0xDE, r.choice([0, 1]))),
      stubret={0x6D1C: lambda r, m: r & ~1 if r % 6 == 0 else r | 1}, trials=30, args=[])
def flash_wait(m):
    """up to 500 status polls; keys are scanned between them, so typing goes on during an erase"""
    lo(m, P0, 13)
    n = 0
    while True:
        m.call(0x61E4)
        m.call(0x3704)
        if m.b[0x58] and m.b[0xDE] == 0:
            m.b[0x58] = 0
            m.call(0xA90, 1, 0x20000099, 8)
        m.call(US, 500)
        m.call(X, 5)
        if not m.call(X, 0) & 1:
            break
        n += 1
        if n >= 500:
            break
    hi(m, P0, 13)


@case(0x6E18, stubret={0x6D1C: 1}, trials=2)
def flash_wait_timeout(m): flash_wait(m)


@case(0x6E78, args=[A24, 0x20002000, lambda r: r.choice([0, 1, 4, 256])])
def flash_program(m, a, src, n):
    lo(m, P0, 13)
    m.call(X, 6)
    hi(m, P0, 13)
    lo(m, P0, 13)
    m.call(X, 2)
    addr3(m, a)
    for k in range(n):
        m.call(X, m.rd(src + k))
    hi(m, P0, 13)


PAGE = lambda r: r.choice([r.getrandbits(23) & ~0xFFF, r.getrandbits(23) & ~3, 0xFFC])  # noqa: E731


@case(0x6ED0, args=[PAGE, 0x20000298])
def flash_store_4k(m, a, src):
    if a & 0xFFF == 0:
        m.call(0x6DD2, a)
        m.call(0x6E18)
    for k in range(16):
        m.call(0x6E78, a + 256 * k, src + 256 * k, 256)
        m.call(0x6E18)


@case(0x6F06, args=[PAGE, 0x20000298, lambda r: r.choice([0, 3, 4, 27, 28])])
def flash_store_words(m, a, src, n):
    for k in range(n >> 2):
        if a & 0xFFF == 0:
            m.call(0x6DD2, a)
            m.call(0x6E18)
        m.call(0x6E78, a, src + 4 * k, 4)
        m.call(0x6E18)
        a += 4


# ------------------------------------------------------------ delays
PRE = {0x40060010: lambda k, s: dice(s) & 7}


@case(0x7F4C, args=[lambda r: r.randrange(50)], io=PRE)
@case(0x7F78, args=[lambda r: r.randrange(50)], io=PRE)
@case(0x7FBE)
@case(0x131E0, args=[lambda r: r.randrange(9)])
@case(0x7FD6, args=[lambda r: r.choice([2, 3, 4, 6, 500])], run=[0x7FBE])
def spin_only(m, *a):
    """no effect but time: (n * 80 >> prescaler) + 1 rounds, 13 rounds, n rounds, n/2 - 1 calls"""


@case(0x7F5E, args=[lambda r: r.randrange(9)])
@case(0x7F8A, args=[lambda r: r.randrange(9)])
@case(0x7FA4, args=[lambda r: r.randrange(9)])
def wait_ms(m, n):
    for _ in range(n):
        m.io(*RELOAD)                               # watchdog
        m.call(0x7F4C if m.case.addr == 0x7F5E else 0x7F78, 100)


# ------------------------------------------------------------ text
PIX, PUT = 0x12712, 0x12778


@case(0x1273E, args=[lambda r: r.randrange(5), lambda r: r.randrange(5), lambda r: r.randrange(5, 9), lambda r: r.randrange(5, 9), U16])
def fill_b(m, x0, y0, x1, y1, c):
    m.call(WIN, x0, y0, x1 - 1, y1 - 1)
    for _ in range((x1 - x0) * (y1 - y0)):
        m.call(PIX, c)


@case(0x12778, args=[U8, U8, U16])
def put_pixel(m, x, y, c):
    m.call(WIN, x, y, x, y)
    m.call(PIX, c)


@case(0x1278C, args=[lambda r: r.randrange(60)] * 4 + [U16])
def line(m, x0, y0, x1, y1, c):
    dx, dy = x1 - x0, y1 - y0
    n, ex, ey = max(abs(dx), abs(dy)), 0, 0
    for _ in range(n + 1):
        m.call(PUT, x0, y0, c)
        ex, ey = ex + abs(dx), ey + abs(dy)
        if ex > n:
            ex -= n
            x0 += (dx > 0) - (dx < 0)
        if ey > n:
            ey -= n
            y0 += (dy > 0) - (dy < 0)


@case(0x12832, args=[U8] * 4 + [U16])
def rectangle(m, x0, y0, x1, y1, c):
    for a in ((x0, y0, x1, y0), (x0, y0, x0, y1), (x0, y1, x1, y1), (x1, y0, x1, y1)):
        m.call(0x1278C, *a, c)


@case(0x12878, args=[lambda r: r.randrange(60, 120)] * 2 + [lambda r: r.randrange(30), U16])
def circle(m, x, y, r, c):
    a, b = 0, r
    while a <= b:
        for dx, dy in ((-b, -a), (b, -a), (-a, b), (-a, -b), (b, a), (a, -b), (a, b), (-b, a)):
            m.call(PUT, x + dx, y + dy, c)
        a += 1
        if a * a + b * b > r * r:
            b -= 1


def bitmap(m, src, count, x, y, w, fg, bg, over):
    """glyph bits, least significant first; a row starts on a new byte"""
    col, cx, cy = 0, x, y
    for k in range(count):
        v = m.f8(src + k)
        for bit in range(8):
            on = v >> bit & 1
            if not over:
                m.call(PIX, fg if on else bg)
                col += 1
                if col % w == 0:
                    col = 0
                    break
            else:
                if on:
                    m.call(PUT, cx, cy, fg)
                cx += 1
                if cx - x == w:
                    cx, cy = x, cy + 1
                    break
    return cy


def glyphs(tab, n, size):
    """Chinese glyphs keyed by their two GB2312 bytes"""
    rec = 2 + size * ((size + 7) // 8)

    def setup(m, r, args):
        k = r.randrange(n + 1)
        m.w[0x2000] = m.rd(tab + rec * k, 2) if k < n else 0x4141
        args[:] = [r.randrange(90), r.randrange(200), 0x20002000, U16(r), U16(r), size, r.choice([0, 0, 1])]

    def model(m, x, y, s, fg, bg, sz, over):
        for k in range(n):
            if m.rd(tab + rec * k, 2) == m.rd(s, 2):
                m.call(WIN, x, y, x + sz - 1, y + sz - 1)
                y = bitmap(m, tab + rec * k + 2, rec - 2, x, y, sz, fg, bg, over)   # tables hold some glyphs twice
    return model, setup


for _a, _t, _n, _s in ((0x12C16, 0x1918E, 5, 12), (0x12B20, 0x19210, 30, 16), (0x12A1C, 0x1960C, 22, 24), (0x12924, 0x19C68, 5, 32)):
    _m, _st = glyphs(_t, _n, _s)
    case(_a, setup=_st, trials=150)(_m)


@case(0x12D0E, args=[lambda r: r.randrange(40), U8, 0x20002000, U16, U16, lambda r: r.choice([12, 16, 24, 32, 18]), lambda r: r.randrange(2)],
      setup=lambda m, r: m.wr(0x20002000, 8, r.choice([0x0000B0B0D1D6, 0xB0B0, 0, 0xD1D6B0B0CCD2])))
def chinese_text(m, x, y, s, fg, bg, size, over):
    fn = {12: 0x12C16, 16: 0x12B20, 24: 0x12A1C, 32: 0x12924}.get(size)
    while m.rd(s) and fn:
        m.call(fn, x, y, s, fg, bg, size, over)
        s, x = s + 2, x + size


FONTS = {12: (0x1552A, 12), 16: (0x1599E, 16), 18: (0x15F8E, 40), 24: (0x167FE, 48), 32: (0x179CE, 64)}
CH = lambda r: r.randrange(0x20, 0x7F)              # noqa: E731


@case(0x12D8C, args=[lambda r: r.randrange(100), lambda r: r.randrange(200), CH, U16, U16, lambda r: r.choice([12, 16, 18, 18, 24, 32, 20]), lambda r: r.choice([0, 0, 1])], trials=120)
def ascii_char(m, x, y, c, fg, bg, size, over):
    w = size >> 1
    m.call(WIN, x, y, x + w - 1, y + size - 1)
    if size in FONTS:
        base, rec = FONTS[size]
        bitmap(m, base + rec * (c - 0x20), size * ((size >> 4) + (w & 7 != 0)), x, y, w, fg, bg, over)


@case(0x12EAE, args=[lambda r: r.randrange(100), lambda r: r.randrange(200), CH, U16, U16, lambda r: r.choice([12, 16, 18, 20, 24, 32, 32, 14]), lambda r: r.choice([0, 0, 1]), lambda r: r.randrange(2)], trials=200)
def half_char(m, x, y, c, fg, bg, size, over, bottom):
    """top or bottom half of a character: the clock is drawn in four short pieces"""
    w = size >> 1
    per = (size >> 4) + (w & 7 != 0)
    first, end = (size * per >> 1, size * per) if bottom else (0, w * per)
    m.call(WIN, x, y, x + w - 1, y + w - 1)
    fonts = {**FONTS, 20: (0x163C6, 40)}
    if size in fonts:
        base, rec = fonts[size]
        bitmap(m, base + rec * (c - 0x20) + first, max(0, end - first), x, y, w, fg, bg, over)


@case(0x1301A, args=[lambda r: r.randrange(40), U8, 0x20002000, U16, U16, lambda r: r.choice([12, 16, 24]), 0],
      setup=lambda m, r: m.wr(0x20002000, 8, r.choice([0x00434241, 0, 0x2041004142434445])))
def ascii_text(m, x, y, s, fg, bg, size, over):
    while m.rd(s):
        m.call(0x12D8C, x, y, m.rd(s), fg, bg, size, over)
        s, x = s + 1, x + (size >> 1)


@case(0x1304A, args=[lambda r: r.randrange(12), lambda r: r.randrange(9)], ret=32)
def power(m, a, n): return a ** n


@case(0x1305E, run=[0x1304A], args=[lambda r: r.randrange(60), U8, lambda r: r.randrange(3000), lambda r: r.randrange(1, 5), U16, U16, lambda r: r.choice([18, 24, 32])])
def number(m, x, y, v, digits, fg, bg, size):
    """leading zeros are drawn"""
    for k in range(digits):
        m.call(0x12D8C, x + k * (size >> 1), y, v // 10 ** (digits - 1 - k) % 10 + 0x30, fg, bg, size, 0)


@case(0x13174, args=[lambda r: r.randrange(60), U8, lambda r: r.randrange(9), lambda r: r.randrange(9), 0x20002000], run=[0x12710])
def picture(m, x, y, w, h, src):
    m.call(WIN, x, y, x + w - 1, y + h - 1)
    for k in range(2 * w * h):
        m.call(0x12708, m.rd(src + k))


# ------------------------------------------------------------ I2C, bit-banged
SCL, SDA = 14, 15
BITS = {P0: lambda k, s: 0x8000 if dice(s, k) & 1 else 0}


@case(0x13D16)
def i2c_start(m):
    hi(m, P0, SCL), m.call(US, 6), out(m, P0, SDA), hi(m, P0, SDA), m.call(US, 6)
    lo(m, P0, SDA), m.call(US, 6), lo(m, P0, SCL)


@case(0x13C48)
def i2c_stop(m):
    out(m, P0, SDA), lo(m, P0, SDA), m.call(US, 6), hi(m, P0, SCL), m.call(US, 6), hi(m, P0, SDA), m.call(US, 6)


@case(0x13C7E, io=BITS, ret=32)
def i2c_get_ack(m):
    """1 = not acknowledged"""
    hi(m, P0, SDA), inp(m, P0, SDA), m.call(US, 6), hi(m, P0, SCL), m.call(US, 6)
    v = m.io(P0) >> SDA & 1
    lo(m, P0, SCL)
    return v


@case(0x13CBC, args=[U8])
def i2c_write(m, v):
    out(m, P0, SDA)
    for k in range(7, -1, -1):
        lo(m, P0, SCL)
        (hi if v >> k & 1 else lo)(m, P0, SDA)
        m.call(US, 6), hi(m, P0, SCL), m.call(US, 6)
    lo(m, P0, SCL)


@case(0x13E5A, io=BITS, ret=8)
def i2c_read(m):
    inp(m, P0, SDA)
    v = 0
    for _ in range(8):
        lo(m, P0, SCL), m.call(US, 6), hi(m, P0, SCL), m.call(US, 6)
        v = v << 1 | m.io(P0) >> SDA & 1
    lo(m, P0, SCL)
    return v


@case(0x13E1E)
def i2c_ack(m):
    out(m, P0, SDA), lo(m, P0, SDA), m.call(US, 6), hi(m, P0, SCL), m.call(US, 6), lo(m, P0, SCL), hi(m, P0, SDA), m.call(US, 6)


@case(0x13F00)
def i2c_nack(m):
    out(m, P0, SDA), hi(m, P0, SDA), m.call(US, 6), hi(m, P0, SCL), m.call(US, 6), m.call(US, 6), lo(m, P0, SCL), lo(m, P0, SDA)


START, STOP, ACK, WR, RD, MACK, NACK = 0x13D16, 0x13C48, 0x13C7E, 0x13CBC, 0x13E5A, 0x13E1E, 0x13F00
ACKS = {ACK: lambda r, m: 1 if r % 12 == 0 else 0}


def send(m, *vs):
    """addressed bytes until one is refused; True if all were acknowledged"""
    for v in vs:
        m.call(WR, v)
        if m.call(ACK):
            return False
    return True


@case(0x13D52, args=[U8] * 3, stubret=ACKS)
def i2c_put(m, dev, reg, v):
    m.call(START)
    send(m, dev, reg, v)
    m.call(STOP)


@case(0x13D8A, args=[U8] * 3 + [lambda r: r.randrange(9)], stubret=ACKS)
def i2c_put_repeat(m, dev, reg, v, n):
    m.call(START)
    send(m, dev, reg, *[v] * n)
    m.call(STOP)


@case(0x13DD4, args=[U8, U8, lambda r: r.randrange(9)], stubret=ACKS)
def i2c_put_block(m, dev, reg, n):
    m.call(START)
    send(m, dev, reg, *[m.b[0x2630 + k] for k in range(n)])
    m.call(STOP)


@case(0x13EA6, args=[U8, U8, lambda r: r.randrange(9)], stubret=ACKS)
def i2c_get_block(m, dev, reg, n):
    """every byte is acknowledged, the last one too"""
    m.call(START)
    if send(m, dev, reg):
        m.call(START)
        if send(m, dev | 1):
            for k in range(n):
                m.b[0x2630 + k] = m.call(RD)
                m.call(MACK)
    m.call(STOP)


# ------------------------------------------------------------ clock chip (0xA2, registers 2..8)
def rtc_setup(m, r):
    for k in range(6):
        if r.random() < .4:
            m.b[0x1CB + k] = m.b[0x2630 + (6, 5, 3, 2, 1, 0)[k]]
    m.b[0x1D9] = r.choice([1, 2])
    m.b[0x1C8] = r.choice([5, 23, 31, 32, 200])


@case(0x7CDC, setup=rtc_setup, trials=150)
def clock_read(m):
    """changed fields only. The day has a wrong clamp: it tests and limits the hour"""
    m.call(0x13EA6, 0xA2, 2, 7)
    b, on = m.b, m.b[0x1D9] == 1
    for reg, raw, val, tens, top, cmd in ((0, 0x1D1, 0x1CA, 7, 59, 0x4E), (1, 0x1D0, 0x1C9, 7, 59, 0x4D), (2, 0x1CF, 0x1C8, 3, 23, 0x4C),
                                          (3, 0x1CE, 0x1C7, 3, None, 0x4B), (5, 0x1CC, 0x1C5, 1, 12, 0x4A), (6, 0x1CB, 0x1C4, 15, 99, 0x49)):
        v = b[0x2630 + reg]
        if v == b[raw]:
            continue
        b[raw] = v
        v = ((v >> 4 & tens) * 10 + (v & 15)) & 0xFF
        b[val] = v if top is None else min(v, top)
        if top is None:
            b[0x1C8] = min(b[0x1C8], 31)
        if on:
            m.call(0xF092, cmd)


FIELDS = (0x1C4, 0x1CB, 15), (0x1C5, 0x1CC, 15), (0x1C7, 0x1CE, 15), (0x1C8, 0x1CF, 7), (0x1C9, 0x1D0, 15), (0x1CA, 0x1D1, 7)


@case(0x7E08)
def bcd_to_binary(m):
    for v, raw, tens in FIELDS:
        m.b[v] = (m.b[raw] >> 4 & tens) * 10 + (m.b[raw] & 15)


@case(0x7E6E)
def binary_to_bcd(m):
    for v, raw, _ in FIELDS:
        m.b[raw] = (m.b[v] // 10 << 4) + m.b[v] % 10


@case(0x7ECA)
def clock_write(m):
    """weekday (register 6) is never set: the buffer byte goes out as it is"""
    m.call(0x7E6E)
    for k, a in ((0, 0x1D1), (1, 0x1D0), (2, 0x1CF), (3, 0x1CE), (5, 0x1CC), (6, 0x1CB)):
        m.b[0x2630 + k] = m.b[a]
    m.call(0x13DD4, 0xA2, 2, 7)


@case(0x7EF8)
def clock_read_old(m):
    """no caller: another register layout"""
    m.call(0x13EA6, 0xA3, 2, 7)
    for raw, k, mask in ((0x1CB, 7, 255), (0x1CC, 6, 0x1F), (0x1CE, 3, 0x3F), (0x1CF, 2, 0x3F), (0x1D0, 1, 0x7F), (0x1D1, 0, 0x7F)):
        m.b[raw] = m.b[0x2630 + k] & mask
    m.call(0x7E08)


# ------------------------------------------------------------ fuel gauge (0xC6)
TRY = {ACK: lambda r, m: 1 if r % 3 else 0}


def patient(m, v):
    """a byte, then up to 100 looks at the acknowledge bit"""
    m.call(WR, v)
    for _ in range(100):
        if m.call(ACK) == 0:
            return True
    m.call(STOP)
    return False


GOUT = lambda m, r, a: a.__setitem__(slice(None), [U8(r), 0x20002000])  # noqa: E731


def gauge_reg_read(m, reg, p):
    m.call(START)
    if not (patient(m, 0xC6) and patient(m, reg)):
        return 1
    m.call(START)
    if not patient(m, 0xC7):
        return 1
    m.wr(p, 1, m.call(RD))
    m.call(NACK)
    m.call(STOP)
    return 0


def gauge_reg_write(m, reg, p):
    m.call(START)
    if not (patient(m, 0xC6) and patient(m, reg) and patient(m, m.rd(p))):
        return 1
    m.call(STOP)
    return 0


DEAD = {ACK: lambda r, m: 1}
NTH = {ACK: lambda r, m: 0 if len([e for e in m.log if e[:2] == ('c', WR)]) < 2 else 1}
NTH3 = {ACK: lambda r, m: 0 if len([e for e in m.log if e[:2] == ('c', WR)]) < 3 else 1}
for _sr, _n in ((TRY, 40), (DEAD, 2), (NTH, 2), (NTH3, 2)):
    case(0x8C00, args=[U8, 0x20002000], stubret=_sr, trials=_n, ret=32)(gauge_reg_read)
    case(0x8C8C, args=[U8, 0x20002000], stubret=_sr, trials=_n, ret=32)(gauge_reg_write)

GR, GW, NAP = 0x8C00, 0x8C8C, 0x131E0
G = dict(outs={GR: (1, 1)}, ins={GW: (1, 1)}, ret=32)
ERR = 0xFFFFFFFF


def fails(*fns, one_in=9):
    return {f: lambda r, m: 0 if r % one_in else 1 for f in fns}


def greg(m, reg):
    r = m.call(GR, reg, None)
    return None if r else m.out[0]


@case(0x13200, stubret=fails(GR), **G)
def gauge_temperature(m):
    """tenths of a degree"""
    v = greg(m, 6)
    return ERR if v is None else (v * 10 >> 1) - 400


@case(0x13228, stubret=fails(GR), **G)
def gauge_millivolts(m):
    h = greg(m, 2)
    if h is None:
        return ERR
    v = greg(m, 3)
    return ERR if v is None else (h << 8 | v) * 5 >> 4


@case(0x13266, stubret=fails(GR), **G)
def gauge_id(m):
    v = greg(m, 0)
    return ERR if v is None else v


@case(0x13282, stubret=fails(GR), **G)
def gauge_read_all(m):
    m.w[0x21CC] = m.call(0x13266)
    m.w[0x21D0] = m.call(0x13228)
    m.w[0x21D8] = m.call(0x13200)
    h = greg(m, 4)
    if h is None:
        return 1
    v = greg(m, 5)
    if v is None:
        return 1
    m.w[0x21D4] = (h << 8 | v) * 100 // 0x6000
    if m.w[0x21D4] > 99:
        m.w[0x21D4] = 100
    m.w[0x21E4] = m.w[0x21E8] = 0
    return 0


@case(0x132E4, stubret=fails(GR, GW), **{**G, 'ret': None})
def gauge_alert_setup(m):
    """writes the alert registers with every alert off (the threshold branches need a
    mode byte that is always 0 here, so they never run)"""
    m.b[0x21DC] = m.b[0x21DD] = 0
    m.h[0x21DE], m.h[0x21E0] = 450, 0
    v = greg(m, 0xB)
    if v is not None and m.call(GW, 0xA, b'\0') == 0:
        m.call(GW, 0xB, bytes([v & 0x80]))


@case(0x13378, stubret=fails(GW), **G)
def gauge_restart(m):
    for v in (0xF0, 0x30, 0):
        if m.call(GW, 8, bytes([v])):
            return 1
        m.call(NAP, 10000)
    return 0


@case(0x133CE, setup=None, trials=120, stubret={**fails(GR, GW, one_in=400), 0x13378: lambda r, m: 0 if r % 9 else 1, 0x13266: lambda r, m: 0xA0 if r % 9 else 0}, **G)
def gauge_load_profile(m):
    for k in range(0x50):
        if m.call(GW, 0x10 + k, bytes([m.b[0x208 + k]])):
            return 1
    v = greg(m, 0xB)
    if v is None or m.call(GW, 0xB, bytes([v | 0x80])) or m.call(0x13378):
        return 1
    for _ in range(11):
        if m.call(0x13266) != 0xA0:
            break
        m.call(NAP, 10000)
    for _ in range(30):
        m.call(NAP, 10000)
        m.call(GR, 4, None)
        v = m.out[0]
        if m.call(GR, 5, None):
            return 1
        if v <= 100:
            break
    return 0


@case(0x13500, stubret={0x13480: lambda r, m: r % 3 % 2, 0x132E4: 0, 0x13282: lambda r, m: r % 2}, ret=8)
def gauge_start(m):
    r, n = m.call(0x13480), 0
    while n < 3 and r:
        r, n = m.call(0x13480), n + 1
    r = m.call(0x132E4)
    return r or m.call(0x13282)


@case(0x1352E, stubret=fails(GW, one_in=3), **G)
def gauge_wake(m):
    if m.call(GW, 8, b'\x30'):
        return 1
    m.call(0x13500)
    return 0


@case(0x135EE, ret=32)
def gauge_refresh(m):
    m.w[0x21D0] = m.call(0x13228)
    m.w[0x21D4] = m.call(0x1354C)
    m.w[0x21D8] = m.call(0x13200)
    return 0


@case(0x1354C, setup=lambda m, r: (m.w.__setitem__(0x204, r.randrange(7)), m.w.__setitem__(0x21D4, r.randrange(101))), stubret=fails(GR), trials=400, **G)
def gauge_percent(m):
    """state of charge / 0.96, with hysteresis of one step around the last value"""
    h = greg(m, 4)
    if h is None:
        return ERR
    v = greg(m, 5)
    if v is None:
        return ERR
    old = m.w[0x21D4]
    if h > 100:                                     # nonsense: keep the old value, restart the gauge on the sixth
        m.w[0x204] += 1
        if m.w[0x204] > 5:
            m.w[0x204] = 0
            m.call(0x1352E)
        return m.w[0x21D4]
    m.w[0x204] = 0
    raw = h << 8 | v
    p, frac = raw * 100 // 0x6000, raw * 10000 // 0x6000 % 100
    if p >= 100:
        return 100
    if (p or frac > 10) and (old - 1) & ERR <= p <= old + 1 and (frac - 20) & ERR > 60:
        return old
    return p


# ------------------------------------------------------------ PWM timers and the rest
T0, T1, T2, T3, T5 = 0x40000000, 0x40002000, 0x40004000, 0x40006000, 0x4000A000


@case(0x13614)
def pwm_outputs_on(m):
    for a, v in ((T0, 0x5A00000F), (T1, 0x5A000000), (T2, 0x5A00000F), (T5, 0x5A00000C)):
        m.io(a + 0x98, v)
    m.io(T1 + 0xA4, 0x7F0)
    m.ioset(T0 + 0x98, 0x5AF00000), m.ioset(T2 + 0x98, 0x5AF00000), m.ioset(T5 + 0x98, 0x5AC00000)


@case(0x1364C)
def pwm_all_zero(m):
    for a in [T1 + 0x20 + 4 * k for k in range(11)] + [T2 + 0x24, T2 + 0x28, T2 + 0x2C, T2 + 0x20, T0 + 0x20, T0 + 0x2C, T0 + 0x28, T0 + 0x24, T5 + 0x28, T5 + 0x2C]:
        m.io(a, 0x5A000000)


T_RST = {a: (lambda k, s: 2 if k < 2 else 0x10) for a in (T0, T1, T2, T3, T5)}


@case(0x1368E, io=T_RST)
def pwm_init(m):
    for b in (0x20, 0x40, 0x80, 0x100, 0x400):
        m.ioset(0x4005E000, b)
    for t in (T0, T1, T2, T3, T5):
        m.io(t + 8, 0x17)
    m.call(0x1364C)
    m.io(T3 + 0x20, 0x5A0000FF)                     # 256 steps: the row timer
    m.ioset(T3 + 0x14, 0x5A000003)
    for a, v in ((T0 + 0x98, 0x5A00000F), (T1 + 0x98, 0x5A000000), (T1 + 0xA0, 0x5A0007F0), (T2 + 0x98, 0x5A00000F), (T5 + 0x98, 0x5A00000C)):
        m.io(a, v)
    m.call(0x13614)
    for t in (T0, T1, T2, T3, T5):
        m.io(t, 2)
        while m.io(t) & 2:
            pass
        m.ioset(t, 1)
    m.io(0xE000E280, 0x80000)
    m.io(0xE000E100, 0x80000)


@case(0x13764)
def pwm_outputs_off(m):
    m.io(T1 + 0xA4, 0)
    for t in (T0, T2, T3, T5):
        m.io(t + 0x98, 0x5A000000)


@case(0x13782)
def pwm_clocks_off(m):
    for b in (0x20, 0x40, 0x80, 0x100, 0x400):
        m.ioclr(0x4005E000, b)


@case(0x8D0C)
def pins_init(m):
    for p, a in ((P0, [(0, 0xFFFF), (8, 0xA0000000), (0x30, 0), (4, 0)]), (P1, [(0, 0xFFFF), (8, 0xA0000000), (0x30, 0x8A), (4, 0)]),
                 (P2, [(0, 0xFFFF), (8, 0), (4, 0)]), (P3, [(0, 0xFFFF), (8, 0), (0x30, 0x80), (4, 0)])):
        for o, v in a:
            m.io(p + o, v)
    for reg in (MODE, LO):                          # LED row gates off
        for p, v in ((P0, 0xB00), (P1, 0x30), (P2, 0x3C00), (P3, 0x73F00)):
            m.ioset(p + reg, v)
    for reg in (MODE, HI):                          # key columns high
        for p, v in ((P0, 0xF0), (P1, 0), (P2, 0x43FF), (P3, 0)):
            m.ioset(p + reg, v)
    m.call(0x7AA4)
    m.call(0xB45C)
    for pin in (14, 15, 2, 3):
        out(m, P0, pin)
        lo(m, P0, pin)


@case(0x8E18)
def watchdog_feed(m):
    m.io(*RELOAD)
    m.io(0x40010000, m.io(0x40010000) & ~4 | 0x5AFA0000)


@case(0x8E2C)
def watchdog_irq_on(m):
    m.io(0xE000E280, 1 << 25)
    m.io(0xE000E100, 1 << 25)
    m.ioclr(0xE000E418, 0xFF00)


@case(0x8E46, args=[U16])
def watchdog_period(m, v):
    m.io(0x40010008, v | 0x5AFA0000)
    m.io(*RELOAD)


@case(0x8E54)
def watchdog_start(m):
    m.io(0x40010000, 0x5AFA0000)
    m.call(0x8E46, 0x3E)
    m.call(0x8E2C)
    m.ioset(0x40010000, 0x5AFA0001)


@case(0x8F68, args=[U8])
def exit_thunk(m, v): m.call(0x13E, v)


@case(0x8F78, ret=32)
def libspace(m): return 0x20002734


@case(0x6F58)
def systick_start(m):
    m.io(0xE000E014, 23999), m.io(0xE000E018, 0xFF), m.io(0xE000E010, 7)


def crystal(m, r):
    m.b[0x26], m.b[0x28] = r.choice([0, 1]), 0
    m.h[0x28] = r.choice([0, 0x58, 0x59, 0x5A])


@case(0x6F68, setup=crystal, io={0x4006002C: lambda k, s: dice(s) & 3})
def systick_irq(m):
    m.ioset(0xE000E010, 0x10000)
    m.call(0x900)
    if m.b[0x26]:
        if m.io(0x4006002C) & 2:
            m.h[0x28] = 0
        else:
            m.h[0x28] += 1
            if m.h[0x28] == 90:
                m.b[0x26] = 0


@case(0x6FB8, args=[lambda r: r.getrandbits(32)])
def srand(m, s):
    """55-word additive generator (C library)"""
    m.w[0x272C], m.w[0x2730] = 0x200026CC, 0x20002650
    for k in range(54, -1, -1):
        m.w[0x2650 + 4 * k] = (s >> 16) + s
        s = s * 0x10DCD + 0x66D619E1 & 0xFFFFFFFF


@case(0x15C, ret=32, setup=lambda m, r: (m.w.__setitem__(0x272C, 0x20002650 + 4 * r.choice([0, 31, 53, 54])), m.w.__setitem__(0x2730, 0x20002650 + 4 * r.choice([0, 20, 54]))))
def rand(m):
    p, q = m.w[0x272C], m.w[0x2730]
    v = m.rd(p, 4) + m.rd(q, 4) & 0xFFFFFFFF
    m.wr(q, 4, v)
    p, q = p + 4, q + 4
    end = 0x2000272B
    if p > end:
        p = 0x20002650
    elif q > end:
        q = 0x20002650
    m.w[0x272C], m.w[0x2730] = p, q
    return v & 0x7FFFFFFF


@case(0x6C16, args=[lambda r: r.randrange(5)])
def second_light_solid(m, k):
    if k < 4:
        for i in range(10):
            m.b[0x1F58 + 3 * i], m.b[0x1F57 + 3 * i], m.b[0x1F59 + 3 * i] = [255 if k in (c, 3) else 0 for c in range(3)]
    m.call(0x6750)
