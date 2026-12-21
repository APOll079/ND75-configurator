#!/usr/bin/env python3
"""Look for other MCU images inside a file (offline, read-only).

  python3 -I blob_scan.py FILE [FILE ...]

Reports Cortex-M vector tables (SP word in SRAM followed by odd handler
addresses in one 1 MB window), 8051 reset/interrupt LJMP patterns (02 hi lo at
0x00/0x03/0x0B/0x13/0x1B, not inside a run of equal bytes), and ASCII / UTF-16
hits for radio-chip vendor names and radio words. Used for
docs/FIRMWARE_DECODE_5.md section 1.8. Nothing is executed.
"""
import re
import struct
import sys

WORDS = (rb'nRF', rb'NORDIC', rb'Beken', rb'BK3', rb'BK5', rb'XN297', rb'Telink', rb'TLSR', rb'CH58', rb'CH57',
         rb'WCH', rb'PAN1', rb'Panchip', rb'HCI', rb'OTA', rb'DFU', rb'dongle', rb'Dongle', rb'2\.4G', rb'receiver',
         rb'Receiver', rb'pair', rb'Pair')
WORDS16 = ('dongle', 'Dongle', 'pair', 'Pair', '2.4G', 'receiver', 'OTA', 'upgrade', 'Upgrade')


def scan(path):
    d = open(path, 'rb').read()
    print('==', path, len(d), 'bytes')
    for i in range(0, len(d) - 64, 4):
        sp, rst = struct.unpack_from('<II', d, i)
        if not (0x20000000 < sp <= 0x20080000 and sp % 4 == 0 and rst & 1):
            continue
        w = struct.unpack_from('<15I', d, i + 4)
        base = rst & 0xFFF00000
        good = sum(1 for x in w if x == 0 or ((x & 1) and (x & 0xFFF00000) == base))
        if good >= 13 and sum(1 for x in w if x) >= 5:
            print('  Cortex-M vector table at 0x%X: SP 0x%08X, reset 0x%08X' % (i, sp, rst))
    n = 0
    for i in range(0, len(d) - 0x30):
        if d[i] == 0x02 and all(d[i + k] in (0x02, 0x32) for k in (3, 0xB, 0x13, 0x1B)):
            tgt = d[i + 1] << 8 | d[i + 2]
            if 0x30 <= tgt and len(set(d[i:i + 0x20])) > 6:
                n += 1
                if n <= 5:
                    print('  8051-like vector pattern at 0x%X (LJMP 0x%04X)' % (i, tgt))
    print('  8051-like patterns: %d' % n)
    for kw in WORDS:
        m = [x.start() for x in re.finditer(kw, d)]
        if m:
            print('  %-10s %4d hits, first at %s' % (kw.decode(), len(m), ', '.join('0x%X' % x for x in m[:4])))
    for kw in WORDS16:
        m = [x.start() for x in re.finditer(re.escape(kw.encode('utf-16le')), d)]
        if m:
            print('  U16 %-8s %4d hits, first at %s' % (kw, len(m), ', '.join('0x%X' % x for x in m[:4])))


if __name__ == '__main__':
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for p in sys.argv[1:]:
        scan(p)
