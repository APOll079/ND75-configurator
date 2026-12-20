"""Render the ND75 V1.03 internal ASCII fonts (0x12D8C) to PNG atlases.
usage: fonts.py IMG OUTDIR"""
import sys, os, zlib, struct
img = open(sys.argv[1], 'rb').read(); out = sys.argv[2]
FONTS = {12: (0x1552A, 12), 16: (0x1599E, 16), 18: (0x15F8E, 40), 24: (0x167FE, 48), 32: (0x179CE, 64)}
def png(path, w, h, px):
    raw = b''.join(b'\0' + bytes(px[y*w:(y+1)*w]) for y in range(h))
    c = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    open(path, 'wb').write(b'\x89PNG\r\n\x1a\n' + c(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 0, 0, 0, 0)) + c(b'IDAT', zlib.compress(raw)) + c(b'IEND', b''))
def glyph(size, ch):
    base, stride = FONTS[size]; w = size // 2; bpr = (w + 7) // 8
    g = img[base + (ch - 0x20) * stride:][:bpr * size]
    return [[(g[y * bpr + x // 8] >> (x % 8)) & 1 for x in range(w)] for y in range(size)]
for size in FONTS:
    w = size // 2; n = 95; cols = 16; rows = 6
    W, H = cols * (w + 2), rows * (size + 2)
    px = [40] * (W * H)
    for i in range(n):
        g = glyph(size, 0x20 + i); ox = (i % cols) * (w + 2) + 1; oy = (i // cols) * (size + 2) + 1
        for y in range(size):
            for x in range(w):
                px[(oy + y) * W + ox + x] = 255 if g[y][x] else 0
    s = 3
    big = [px[(y // s) * W + x // s] for y in range(H * s) for x in range(W * s)]
    png(os.path.join(out, 'font%d.png' % size), W * s, H * s, big)
    print(size, 'table %#x stride %d glyph %dx%d end %#x' % (FONTS[size][0], FONTS[size][1], w, size, FONTS[size][0] + 95 * FONTS[size][1]))
