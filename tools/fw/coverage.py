#!/usr/bin/env python3
"""How much of the ND75 V1.03 code is understood, by bytes (static).

Two independent counts:

  docs    the old heuristic: a function takes the best H / M-H / M / L tag that
          a doc line attaches to its start address. Cheap, and it measures what
          the docs claim, not what was checked. With --set old it reads only the
          files the first count read (FIRMWARE_COMPLETENESS.md section 1).
  table   the curated table functions.tsv next to this script: one row per
          function (addr, size, name, conf, basis, evidence). H there means:
            basis E  a Python model was compared with the emulated code
                     (difftest.py) and every compared effect matched, with at
                     least 90% of its instruction bytes run (difftest_results.tsv), or
            basis R  every instruction was read and every effect is accounted
                     for in the note / doc section named in the evidence column.
          Anything less is M-H, M or L.

usage: python3 -I coverage.py IMG docs [--set old|all] [--pick best|first] [--rev GITREV] [--list]
       python3 -I coverage.py IMG table [--list CONF]
       python3 -I coverage.py IMG data          (data.tsv: every byte that is not code)
"""
import os
import re
import subprocess
import sys
from collections import Counter, defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import funcs  # noqa: E402

DOCS = os.path.join(HERE, '..', '..', 'docs')
OLD = ['FIRMWARE_MAP.md', 'FIRMWARE_MAP_2.md', 'FIRMWARE_NOTES.md', 'FIRMWARE_LED_EXACT.md',
       'HANDOFF.md', 'ND75_PROTOCOL_SPEC.md', 'ND75_BOOT_PAD_CHECKLIST.md']
NEWER = ['FIRMWARE_COMPLETENESS.md', 'FIRMWARE_DECODE_3.md', 'FIRMWARE_DECODE_4.md', 'FIRMWARE_DECODE_5.md',
         'FIRMWARE_RADIO_IMAGE.md', 'FIRMWARE_UI_WIRELESS.md', 'SN32F290_MANUAL_CHECK.md']
NOT_FUNCS = {0xF15C}            # middle of the draw pump 0xF0AA (FIRMWARE_MAP_2 section 1)
RANK = {'H': 5, 'M-H': 4, 'M': 3, 'L': 2, 'U': 1, None: 0}
TAG = r'(M-H|H/M|M-L|H|M|L|U)'


def functions(img):
    """[(start, end)] of every function; the extents include literal pools and
    switch tables, and together cover the four code segments."""
    _, starts, _ = funcs.analyse(img)
    starts = sorted((set(starts) | {0xC0}) - NOT_FUNCS)
    out = []
    for k, s in enumerate(starts):
        e = funcs.seg_of(s)[1]
        if e == 0x8000:
            e = 0x7FFC                      # three ROM constants end this segment
        if k + 1 < len(starts):
            e = min(e, starts[k + 1])
        out.append((s, e))
    return out


def read_doc(name, rev):
    if rev:
        return subprocess.run(['git', '-C', HERE, 'show', f'{rev}:docs/{name}'], capture_output=True, text=True).stdout
    return open(os.path.join(DOCS, name), encoding='utf-8').read()


def tags(starts, names, rev=None, pick='best'):
    """best (or first) tag per function start; 'named' = start address cited at all."""
    named, best = set(), defaultdict(lambda: None)
    for n in names:
        for line in read_doc(n, rev).splitlines():
            hits = [(m.start(), m.end(), int(m.group(1), 16)) for m in re.finditer(r'0x([0-9A-Fa-f]{2,5})\b', line)]
            hits = [h for h in hits if h[2] in starts]
            if not hits:
                continue
            cells = [c.strip() for c in line.strip().strip('|').split('|')] if line.lstrip().startswith('|') else []
            row = next((m.group(1) for c in reversed(cells) for m in [re.match(TAG + r'(?![\w-])', c)] if m), None)
            for k, (a, b, f) in enumerate(hits):
                named.add(f)
                t = row
                if t is None:
                    rest = line[b:]
                    m = re.search(r'(?:\(|\s)' + TAG + r'(?=[\s,.;:)]|$)', rest)
                    t = m.group(1) if m else None
                if n == 'FIRMWARE_LED_EXACT.md':
                    t = 'H'
                t = {'H/M': 'M-H', 'M-L': 'L'}.get(t, t)
                if (RANK[t] > RANK[best[f]]) if pick == 'best' else (best[f] is None):
                    best[f] = t
    return named, best


def report(rows, total, order, what='functions'):
    n, b = Counter(), Counter()
    for conf, size in rows:
        n[conf] += 1
        b[conf] += size
    for c in order:
        if n[c]:
            print(f"  {c:9} {n[c]:4d} {what} {b[c]:6d} bytes  {100 * b[c] / total:5.1f}%")


def load_table():
    out = []
    for line in open(os.path.join(HERE, 'functions.tsv'), encoding='utf-8'):
        if line.startswith('#') or not line.strip():
            continue
        c = line.rstrip('\n').split('\t')
        out.append((int(c[0], 16), int(c[1]), *c[2:6]))
    return out


def data(img, fs):
    rows = [(int(c[0], 16), int(c[1]), c[2], c[3]) for c in
            (ln.rstrip('\n').split('\t') for ln in open(os.path.join(HERE, 'data.tsv'), encoding='utf-8') if not ln.startswith('#'))]
    pos, holes = 0, []
    for a, n in sorted([(s, e - s) for s, e in fs] + [(r[0], r[1]) for r in rows]):
        if a != pos:
            holes.append((hex(pos), hex(a)))
        pos = a + n
    if holes or pos != len(img):
        sys.exit(f'gaps or overlaps between code and data: {holes}, end {pos:#x}')
    fill = sum(r[1] for r in rows if r[2] == 'fill')
    print(f"{len(rows)} regions, {sum(r[1] for r in rows)} bytes ({fill} of them fill); code and data cover the image without gap or overlap")
    report([(r[3], r[1]) for r in rows if r[2] != 'fill'], sum(r[1] for r in rows) - fill, ['H', 'M-H', 'M', 'L'], 'regions')


def main():
    img = open(sys.argv[1], 'rb').read()
    fs = functions(img)
    size = {s: e - s for s, e in fs}
    total = sum(size.values())
    print(f"{len(fs)} functions, {total} bytes (extents, with literal pools and switch tables)")
    if sys.argv[2] == 'data':
        return data(img, fs)
    if sys.argv[2] == 'docs':
        rev = sys.argv[sys.argv.index('--rev') + 1] if '--rev' in sys.argv else None
        names = OLD if '--set' in sys.argv and sys.argv[sys.argv.index('--set') + 1] == 'old' else OLD + NEWER
        pick = sys.argv[sys.argv.index('--pick') + 1] if '--pick' in sys.argv else 'best'
        named, best = tags(size, names, rev, pick)
        rows = [((best[s] or 'untagged') if s in named else 'unnamed', size[s]) for s in size]
        report(rows, total, ['H', 'M-H', 'M', 'L', 'U', 'untagged', 'unnamed'])
        if '--list' in sys.argv:
            for s in size:
                if best[s] != 'H':
                    print(f"{s:#07x} {size[s]:5d} {best[s] if s in named else 'unnamed'}")
        return
    tab = load_table()
    bad = [r for r in tab if size.get(r[0]) != r[1]] + [s for s in size if s not in {r[0] for r in tab}]
    if bad:
        sys.exit(f'table does not match the image: {bad[:5]}')
    done = {}
    for line in open(os.path.join(HERE, 'difftest_results.tsv'), encoding='utf-8'):
        if not line.startswith('#'):
            c = line.split('\t')
            done[int(c[0], 16)] = int(c[3]) == 0 and int(c[4]) >= 0.9 * int(c[5])
    weak = [hex(r[0]) for r in tab if r[4] == 'E' and not done.get(r[0])]
    if weak:
        sys.exit(f'basis E without a passing comparison: {weak}')
    report([(r[3], r[1]) for r in tab], total, ['H', 'M-H', 'M', 'L'])
    hs = [(r[4], r[1]) for r in tab if r[3] == 'H']
    print(' H by basis:')
    report(hs, total, sorted({h[0] for h in hs}))
    if '--list' in sys.argv:
        want = sys.argv[sys.argv.index('--list') + 1]
        for r in tab:
            if r[3] == want:
                print(f"{r[0]:#07x} {r[1]:5d} {r[2]:28} {r[4]:2} {r[5]}")


if __name__ == '__main__':
    main()
