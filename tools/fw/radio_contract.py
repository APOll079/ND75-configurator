#!/usr/bin/env python3
"""What the MCU firmware expects from the radio module (offline, Unicorn).

  python3 -I radio_contract.py FW.bin [silent|noevent|retry|down|modekey|all]

Plays module behaviours against the real V1.03 image in session.py and prints
every UART frame the MCU sends, with virtual time, plus sleep entries (PC
0x29E, the WFI of the wireless sleep path) and UI events:

  silent   2.4G, the module never answers anything (no ACK, no events);
           a key is tapped at +4 s.
  noevent  2.4G, the module ACKs every frame but never sends 5B 32.
  retry    2.4G, link up (5B 32), then ACKs stop: one key tap.
  down     2.4G, link up, then 5B 33 (link lost), a key tap, then 5B 32.
  modekey  USB boot, then Fn+R (switch to 2.4G) with a module that only ACKs.

Nothing is sent anywhere; times are virtual (150 us per slice), so M.
See docs/FIRMWARE_DECODE_5.md section 1.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from session import Session  # noqa: E402

ACK = b'\x61\x0d\x0a'


def ev(t, c):
    return bytes((t, c, (t + c) & 0xFF))


def make(path, link, ack):
    img = bytearray(open(path, 'rb').read())
    img[0x8001] = 19
    img[0x800A] = link
    s = Session(bytes(img))
    s.auto_ack = ack
    s.mark(0x29E, 0x10794)
    s.watch(0x200001D9)            # UI state
    s.boot()
    return s


def show(s, t0=0.0, label=''):
    print('## ' + label)
    for t, f in s.uart_tx:
        if f != ACK:
            print('  %9.1f ms  %s' % (t - t0, f.hex(' ')))
    acks = sum(1 for _, f in s.uart_tx if f == ACK)
    if acks:
        print('  (MCU sent %d ACKs 61 0D 0A)' % acks)
    sl = s.pc_marks.get(0x29E, [])
    print('  sleep (WFI at 0x29E) at: %s' % [round(x - t0) for x in sl][:6])
    ui = [(round(t - t0), v) for t, pc, a, sz, v in s.watch_log if a == 0x200001D9]
    print('  UI state writes: %s' % ui[:12])


def sec_silent(path):
    s = make(path, 2, ack=False)
    s.run_ms(4000)
    s.tap('a', hold_ms=80, gap_ms=80)
    s.run_ms(10000)
    show(s, label='2.4G, module silent; key "a" tapped at 4.0 s')


def sec_noevent(path):
    s = make(path, 2, ack=True)
    s.run_ms(4000)
    s.tap('a', hold_ms=80, gap_ms=80)
    s.run_ms(10000)
    show(s, label='2.4G, module only ACKs (never 5B 32); key "a" tapped at 4.0 s')


def sec_retry(path):
    s = make(path, 2, ack=True)
    s.run_ms(3000)
    s.inject(ev(0x5B, 0x32))
    s.run_ms(400)
    s.auto_ack = False
    n = len(s.uart_tx)
    t0 = s.t_ms
    s.tap('a', hold_ms=80, gap_ms=200)
    s.uart_tx = s.uart_tx[n:]
    show(s, t0, label='2.4G link up, ACKs stop; key "a" tapped at 0')


def sec_down(path):
    s = make(path, 2, ack=True)
    s.run_ms(3000)
    s.inject(ev(0x5B, 0x32))
    s.run_ms(400)
    s.inject(ev(0x5B, 0x33))
    s.run_ms(100)
    n = len(s.uart_tx)
    t0 = s.t_ms
    s.press('a'); s.run_ms(300)
    s.inject(ev(0x5B, 0x32)); s.run_ms(300)
    s.release('a'); s.run_ms(300)
    s.uart_tx = s.uart_tx[n:]
    show(s, t0, label='2.4G: 5B 33 (link lost), key "a" held from 0, 5B 32 at +300 ms, released at +600 ms')
    print('  R[7] link-down now %d, R[0xB] %d' % (s.u8(0x200000E3), s.u8(0x200000E7)))


def sec_modekey(path):
    s = make(path, 0, ack=True)
    s.run_ms(3000)
    n = len(s.uart_tx)
    t0 = s.t_ms
    s.press('fn'); s.run_ms(60); s.press('r'); s.run_ms(120); s.release('r'); s.run_ms(60); s.release('fn')
    s.run_ms(12000)
    s.uart_tx = s.uart_tx[n:]
    show(s, t0, label='USB -> Fn+R (2.4G), module only ACKs')


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    path = sys.argv[1]
    what = sys.argv[2] if len(sys.argv) > 2 else 'all'
    for name, fn in (('silent', sec_silent), ('noevent', sec_noevent), ('retry', sec_retry),
                     ('down', sec_down), ('modekey', sec_modekey)):
        if what in (name, 'all'):
            fn(path)


if __name__ == '__main__':
    main()
