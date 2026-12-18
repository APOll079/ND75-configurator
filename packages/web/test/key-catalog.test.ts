import { describe, expect, it } from 'vitest';
import { encodeBinding, KeyPage } from '@control-room/protocol';
import { buildCatalog, withModifiers, COMBO_MODIFIERS } from '../src/lib/key-catalog';
import { bindingLabel } from '../src/lib/binding-label';
import { LEGENDS_SV, LEGENDS_US } from '../src/lib/legends';

const all = (legends = LEGENDS_US) => buildCatalog(legends).flatMap((g) => g.entries);
const kbUsages = () =>
  all()
    .filter((e) => e.binding.page === KeyPage.Keyboard)
    .map((e) => e.binding.usageLow);

describe('key catalog', () => {
  it('has the ISO keys, F13-F24, numpad and Menu', () => {
    const u = kbUsages();
    for (const code of [0x32, 0x64, 0x65, 0x53, 0x58, 0x62, 0x63]) expect(u).toContain(code);
    for (let c = 0x68; c <= 0x73; c++) expect(u).toContain(c);
  });

  it('every entry has a real name, never raw hex', () => {
    for (const e of all()) {
      expect(e.label).not.toMatch(/^0x/);
      expect(bindingLabel(e.binding)).not.toMatch(/0x/);
    }
  });

  it('ids are unique', () => {
    const ids = all().map((e) => e.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('modifiers use the modifier-byte form, like AltGr in the official export', () => {
    const altgr = all().find((e) => e.label === 'AltGr')!;
    expect(encodeBinding(altgr.binding)).toEqual([2, 0x40, 0, 0]);
  });

  it('leaves out Fn and power keys', () => {
    const labels = all().map((e) => e.label);
    for (const l of ['FN', 'Fn', 'Power', 'Sleep', 'Wake']) expect(labels).not.toContain(l);
  });

  it('builds combos', () => {
    const c = all().find((e) => e.label === 'C')!;
    const ctrl = COMBO_MODIFIERS.find(([n]) => n === 'Ctrl')![1];
    const b = withModifiers(c, ctrl);
    expect(encodeBinding(b)).toEqual([2, 1, 6, 0]);
    expect(bindingLabel(b)).toBe('CTRL+C');
    // Media keys don't take modifiers.
    const play = all().find((e) => e.label === 'Play/pause')!;
    expect(withModifiers(play, ctrl)).toBe(play.binding);
  });

  it('shows Swedish legends for the symbol keys', () => {
    const labels = all(LEGENDS_SV).map((e) => e.label);
    expect(labels).toEqual(expect.arrayContaining(['Ö', 'Ä', 'Å']));
  });
});
