#!/usr/bin/env python3
"""Emulated check of the MCU <-> radio-module UART frames (MCU side).

Runs the real link-service routine 0x4448 (TX scheduler + RX parser 0x4818)
inside Unicorn, one step at a time: it raises one "pending" flag, lets 0x4448
build and start the frame, and prints the bytes the firmware hands to the UART
TX routine 0x13BDE. Module->MCU frames are injected through the RX buffer the
way the RX ISR and its 1 ms idle timer would.

Nothing is sent anywhere: the UART is a hook in the emulator. Analysis only.

  python3 -I tools/fw/link_trace.py fw.bin

fw.bin is the 262144-byte V1.03 image (word sum 0x25FD), see README.md.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ui_emu as U  # noqa: E402

R = U.R  # 0x200000DC


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    e = U.boot(open(sys.argv[1], 'rb').read())
    U.home(e, link=2)                         # 2.4G mode, home screen
    e.events = []

    def step(label, rx=None, **flags):
        if rx is not None:
            e.uart_tx = []
            U.rx(e, rx)
            n = 0
            while e.peek(U.RXRDY) and n < 8:      # bursts: one triple per pass
                e.poke(R, 0); e.call(0x4448); e.drain(); n += 1
        else:
            e.uart_tx = []
        for a, v in flags.get('pokes', ()):
            if isinstance(v, (bytes, bytearray)):
                e.uc.mem_write(a, bytes(v))
            else:
                e.poke(a, v)
        e.poke(R, 1); e.poke(R + 8, 0); e.poke(U.RXRDY, 0)   # TX ready, not suspended
        e.call(0x4448)
        out = ' | '.join(b.hex(' ') for b in e.uart_tx) or '(nothing)'
        r = e.uc.mem_read(R, 0x22)
        print('%-34s TX: %-48s R7=%d RF=%d retry R16=%d R17=%d len R15=%d hostLED=%02X' % (
            label, out, r[7], r[0xF], r[0x16], r[0x17], r[0x15], e.peek(0x200012EC)))
        e.events and print('%34s UI events: %s' % ('', ' '.join('%02X' % v for v in e.events)))
        e.events = []

    step('idle')
    step('RX 5B 32 (link up)', rx=bytes([0x5B, 0x32, 0x8D]))
    step('RX 5A 02 (host LED = Caps)', rx=bytes([0x5A, 0x02, 0x5C]))
    step('RX 61 0D 0A (ACK)', rx=bytes([0x61, 0x0D, 0x0A]))
    step('boot report pending [0x58]', pokes=[(0x20000058, 1), (0x20000099, bytes([2, 0, 4, 0, 0, 0, 0, 0]))])
    step('RX 61 0D 0A (ACK)', rx=bytes([0x61, 0x0D, 0x0A]))
    step('NKRO pending [0x5C]', pokes=[(0x2000005C, 1), (0x20001381, bytes(range(1, 15)))])
    step('consumer pending [0x5A]', pokes=[(0x2000005A, 1), (0x20000075, bytes([0xE9, 0x00]))])
    step('system pending [0x5B]', pokes=[(0x2000005B, 1), (0x20000071, 0x02)])
    step('mouse pending [0x59]', pokes=[(0x20000059, 1), (0x2000008D, bytes([1, 5, 0xFB, 0, 0]))])
    step('vendor pending [0x5D]', pokes=[(0x2000005D, 1), (0x20000081, bytes([0xA6, 0xFF, 0x01]))])
    step('link command R[0xD], R[0x21]=31', pokes=[(R + 0xD, 1), (R + 0x21, 0x31)])
    step('battery R[0xE]', pokes=[(R + 0xE, 1)])
    step('RX 5B 33 (link lost)', rx=bytes([0x5B, 0x33, 0x8E]))
    step('boot report while link down', pokes=[(0x20000058, 1)])
    step('(next pass)')
    step('RX 5B 31 (pairing)', rx=bytes([0x5B, 0x31, 0x8C]))
    step('RX bad checksum 5B 32 00', rx=bytes([0x5B, 0x32, 0x00]))
    step('RX 5B 33 (link lost again)', rx=bytes([0x5B, 0x33, 0x8E]))
    step('RX 6 bytes 5A 01 5B 5B 32 8D', rx=bytes([0x5A, 0x01, 0x5B, 0x5B, 0x32, 0x8D]))
    step('RX 6 bytes 61 0D 0A 5B 32 8D', rx=bytes([0x61, 0x0D, 0x0A, 0x5B, 0x32, 0x8D]))
    step('RX 9 bytes 61 0D 0A x2 + 5A 01 5B', rx=bytes([0x61, 0x0D, 0x0A] * 2 + [0x5A, 0x01, 0x5B]))


if __name__ == '__main__':
    main()
