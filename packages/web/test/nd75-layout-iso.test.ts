import { describe, expect, it } from 'vitest';
import { decodeKeymap, KEYMAP_PACKET_COUNT, PACKET_SIZE } from '@control-room/protocol';
import { ND75_ANSI, ISO_ENTER_BOTTOM } from '../src/lib/nd75-layout';
import { ND75_ISO, ISO_HASH_SLOT, ANSI_BACKSLASH_SLOT } from '../src/lib/nd75-layout-iso';
import { bindingLabel } from '../src/lib/binding-label';
import { LEGENDS_SV } from '../src/lib/legends';
import { key } from '@control-room/protocol';

// page.pageNumber of every key in the official configurator's exported
// profile (`rowList0`), row by row, as exported from an ND75 ISO.
const OFFICIAL_ROWS: string[][] = [
  ['0.1', '0.2', '0.3', '0.4', '0.5', '0.6', '0.7', '0.8', '0.9', '0.10', '0.11', '0.12', '0.13', '7.7', '7.4'],
  ['1.3', '1.4', '1.5', '1.6', '1.7', '1.8', '1.9', '1.10', '1.11', '1.12', '1.13', '1.14', '1.15', '6.7', '7.6'],
  ['2.5', '2.6', '2.7', '2.8', '2.9', '2.10', '2.11', '2.12', '2.13', '2.14', '2.15', '3.0', '3.1', '4.3', '7.9'],
  ['3.7', '3.8', '3.9', '3.10', '3.11', '3.12', '3.13', '3.14', '3.15', '4.0', '4.1', '4.2', '5.5', '6.11'],
  ['4.9', '4.10', '4.11', '4.12', '4.13', '4.14', '4.15', '5.0', '5.1', '5.2', '5.3', '5.4', '6.5'],
  ['5.11', '5.12', '5.13', '5.14', '6.0', '6.2', '6.3', '6.4', '6.6'],
];
const id = (k: { page: number; pageNumber: number }) => `${k.page}.${k.pageNumber}`;

describe('ND75 ISO layout', () => {
  it('uses exactly the official slots, minus the ANSI backslash', () => {
    const expected = OFFICIAL_ROWS.flat().filter((s) => s !== '4.3').sort();
    expect(ND75_ISO.keys.map(id).sort()).toEqual(expected);
  });

  it('has unique slots that match page * 16 + pageNumber', () => {
    const slots = ND75_ISO.keys.map((k) => k.slot);
    expect(new Set(slots).size).toBe(slots.length);
    for (const k of ND75_ISO.keys) expect(k.slot).toBe(k.page * 16 + k.pageNumber);
  });

  it('puts the ISO key (6.11) after quote, and drops 4.3', () => {
    const home = ND75_ISO.keys.filter((k) => k.row === 3).sort((a, b) => a.col - b.col);
    expect(home.map(id).slice(-2)).toEqual(['4.2', '6.11']);
    expect(ND75_ISO.keys.find((k) => k.slot === ISO_HASH_SLOT)?.col).toBe(51);
    expect(ND75_ISO.keys.some((k) => k.slot === ANSI_BACKSLASH_SLOT)).toBe(false);
    expect(ND75_ANSI.keys.some((k) => k.slot === ISO_HASH_SLOT)).toBe(false);
  });

  it('draws Enter (5.5) as ISO Enter in rows 2-3', () => {
    const enter = ND75_ISO.keys.find((k) => k.slot === 5 * 16 + 5)!;
    expect(enter).toMatchObject({ row: 2, col: 54, width: 6, shape: 'iso-enter' });
  });

  it('splits left Shift with a slotless key left of Z', () => {
    const shift = ND75_ISO.keys.find((k) => k.slot === 4 * 16 + 9)!;
    const z = ND75_ISO.keys.find((k) => k.slot === 4 * 16 + 10)!;
    expect(shift).toMatchObject({ row: 4, col: 0, width: 5 });
    expect(ND75_ISO.fixedKeys).toHaveLength(1);
    expect(ND75_ISO.fixedKeys[0]).toMatchObject({ row: 4, col: 5, width: 4 });
    expect(z.col).toBe(9);
  });

  it('matches key positions measured from a photo of the ND75 ISO', () => {
    // [row, label, start in u, width in u], measured at 1u = 37.5px.
    const measured: [number, string, number, number][] = [
      [0, 'ESC', 0, 1], [0, 'F1', 1.25, 1], [0, 'F4', 4.25, 1], [0, 'F5', 5.5, 1],
      [0, 'F8', 8.5, 1], [0, 'F9', 9.75, 1], [0, 'F12', 12.75, 1], [0, 'DEL', 14, 1], [0, 'INS', 15, 1],
      [1, 'BACKSPACE', 13, 2], [1, 'PGUP', 15, 1],
      [2, 'TAB', 0, 1.5], [2, 'ENTER', 13.5, 1.5], [2, 'PGDN', 15, 1],
      [3, 'CAPS', 0, 1.75], [3, '#', 12.75, 1],
      [4, 'SHIFT', 0, 1.25], [4, 'Z', 2.25, 1], [4, '↑', 14, 1],
      [5, 'CTRL', 0, 1.25], [5, 'SPACE', 3.75, 6.25], [5, 'FN', 10, 1.25],
      [5, '←', 13, 1], [5, '↓', 14, 1], [5, '→', 15, 1],
    ];
    for (const [row, label, start, width] of measured) {
      const k = ND75_ISO.keys.find((x) => x.row === row && x.label === label);
      expect(k, `${label} in row ${row}`).toBeDefined();
      expect([k!.col / 4, k!.width / 4], label).toEqual([start, width]);
    }
    const rshift = ND75_ISO.keys.filter((k) => k.label === 'SHIFT').find((k) => k.col > 0)!;
    expect([rshift.col / 4, rshift.width / 4]).toEqual([12.25, 1.75]);
    // The LCD fills the right column beside rows 3-4; no key sits there.
    expect(ND75_ISO.keys.some((k) => k.col === 60 && (k.row === 3 || k.row === 4))).toBe(false);
  });

  it('never overlaps keys within a row', () => {
    for (let row = 0; row < 6; row++) {
      const spans = [
        ...ND75_ISO.keys.filter((k) => k.row === row).map((k) => [k.col, k.col + k.width]),
        ...ND75_ISO.fixedKeys.filter((f) => f.row === row).map((f) => [f.col, f.col + f.width]),
        ...ND75_ISO.keys
          .filter((k) => k.shape === 'iso-enter' && k.row + 1 === row)
          .map((k) => [k.col + k.width - ISO_ENTER_BOTTOM, k.col + k.width]),
      ].sort((a, b) => a[0]! - b[0]!);
      for (let i = 1; i < spans.length; i++) expect(spans[i]![0]).toBeGreaterThanOrEqual(spans[i - 1]![1]!);
    }
  });

  it('leaves the ANSI layout unchanged', () => {
    expect(ND75_ANSI.keys.map(id)).not.toContain('6.11');
    expect(ND75_ANSI.keys.map(id)).toContain('4.3');
    expect(ND75_ANSI.fixedKeys).toEqual([]);
  });
});

describe('binding labels for read keymaps', () => {
  it("labels the export's base-layer override at 5.13 (Alt) as AltGr", () => {
    // The official export stored [0x02, 0x40, 0x00, 0x00] at page 5, byte 52.
    const packets = Array.from({ length: KEYMAP_PACKET_COUNT }, () => new Uint8Array(PACKET_SIZE));
    packets[5]!.set([0x02, 0x40, 0x00, 0x00], 52);
    const map = decodeKeymap(packets);
    expect(bindingLabel(map[5 * 16 + 13]!)).toBe('ALTGR');
    expect(bindingLabel(map[0]!)).toBe('—');
  });

  it('labels plain keys, ISO usages and consumer keys', () => {
    const packets = Array.from({ length: KEYMAP_PACKET_COUNT }, () => new Uint8Array(PACKET_SIZE));
    packets[0]!.set([0x02, 0x00, 0x04, 0x00], 4); // slot 1: A
    packets[0]!.set([0x02, 0x00, 0x32, 0x00], 8); // slot 2: Non-US #
    packets[0]!.set([0x02, 0x01, 0x06, 0x00], 12); // slot 3: Ctrl+C
    packets[0]!.set([0x03, 0xe9, 0x00, 0x00], 16); // slot 4: Vol+
    const map = decodeKeymap(packets);
    expect(map.slice(1, 5).map((b) => bindingLabel(b))).toEqual(['A', '#', 'CTRL+C', 'VOL+']);
  });

  it('uses Swedish legends for character keys when given', () => {
    expect(bindingLabel(key(0x33), LEGENDS_SV)).toBe('Ö');
    expect(bindingLabel(key(0x34), LEGENDS_SV)).toBe('Ä');
    expect(bindingLabel(key(0x2f), LEGENDS_SV)).toBe('Å');
    expect(bindingLabel(key(0x33))).toBe(';');
    expect(bindingLabel(key(0x04), LEGENDS_SV)).toBe('A');
  });
});
