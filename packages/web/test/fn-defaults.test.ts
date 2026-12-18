import { describe, expect, it } from 'vitest';
import base from '../src/lib/nd75-layout-base.json';
import fn from '../src/lib/nd75-layout-fn.json';
import { FN_DEFAULTS, FN_LOCKED } from '../src/lib/fn-defaults';

type Entry = { key: string; page: number; pageNumber: number };
const entries = (rows: { keys: Entry[] }[]) => {
  const out = new Map<number, string>();
  for (const r of rows) for (const k of r.keys) out.set(k.page * 16 + k.pageNumber, k.key);
  return out;
};

describe('Fn layer defaults', () => {
  it('cover exactly the keys whose Fn function differs in the official data', () => {
    const b = entries(base as never);
    const f = entries(fn as never);
    const differing = [...f]
      .filter(([s, k]) => b.get(s) !== k)
      .map(([s]) => s)
      .sort((x, y) => x - y);
    expect(
      Object.keys(FN_DEFAULTS)
        .map(Number)
        .sort((x, y) => x - y)
    ).toEqual(differing);
  });

  it('use the official names', () => {
    const f = entries(fn as never);
    expect(f.get(0 * 16 + 1)).toBe('Reset');
    expect(FN_DEFAULTS[2 * 16 + 6]?.cap).toBe('BT1');
    expect(f.get(7 * 16 + 6)).toBe('RGB\nEffect');
    expect(f.get(6 * 16 + 5)).toBe('+\nBright');
    expect(FN_DEFAULTS[6 * 16 + 5]?.cap).toBe('Bright +');
  });

  it('lock those keys and X, but not normal keys', () => {
    expect(FN_LOCKED.has(2 * 16 + 6)).toBe(true);
    expect(FN_LOCKED.has(4 * 16 + 11)).toBe(true);
    expect(FN_LOCKED.has(4 * 16 + 10)).toBe(false); // Z
    expect(FN_LOCKED.has(7 * 16 + 4)).toBe(false); // the user's Fn+Del = Insert
  });
});
