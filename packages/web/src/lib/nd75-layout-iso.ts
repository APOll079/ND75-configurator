/**
 * Physical layout of the Chilkey ND75 ISO.
 *
 * Derived from the ANSI layout in `nd75-layout.ts`. Slot numbers come from the
 * official configurator's own data (its exported profile JSON, `rowList0` /
 * `rowList1`, and the `Jg` / `pk` structures in `nd75-layout-*.json`):
 *
 * - Enter keeps slot 5.5 (page 5, pageNumber 5); only the cap shape changes.
 * - The key between ' and Enter is slot 6.11. The official data tags it `ISO`
 *   (the ANSI backslash at 4.3 is tagged `ANSI`). On an ISO board 4.3 sits
 *   under the ISO Enter, so it isn't drawn.
 * - The key between left Shift and Z has NO slot in the official data: left
 *   Shift is 4.9 and Z is 4.10, with nothing in between. On a real ND75 ISO it
 *   sends KEY_102ND (HID 0x64, `<` `>` on most ISO layouts) straight from the
 *   firmware. We draw it, but it can't be read or remapped through this
 *   protocol, so it is a `FixedKey` with no slot.
 */

import { key } from '@control-room/protocol';
import {
  ND75_ANSI,
  ROW_0,
  ROW_1,
  ROW_5,
  U,
  layoutRow,
  type KeyboardLayoutDef,
  type PhysicalKey,
} from './nd75-layout';

/** HID usage for the ISO key next to Enter (Keyboard Non-US # and ~). */
export const HID_NON_US_HASH = 0x32;
/** HID usage for the ISO key left of Z (Keyboard Non-US \ and |, KEY_102ND). */
export const HID_NON_US_BACKSLASH = 0x64;

/** Slot of the ISO key between ' and Enter (page 6, pageNumber 11). */
export const ISO_HASH_SLOT = 6 * 16 + 11;
/** Slot of the ANSI backslash (page 4, pageNumber 3), absent on ISO. */
export const ANSI_BACKSLASH_SLOT = 4 * 16 + 3;

function ansiRow(index: number): PhysicalKey[] {
  return ND75_ANSI.keys.filter((k) => k.row === index);
}

function find(row: PhysicalKey[], slot: number): PhysicalKey {
  const k = row.find((x) => x.slot === slot);
  if (!k) throw new Error(`ND75 ANSI layout has no slot ${slot}`);
  return k;
}

const toDef = (k: PhysicalKey) => ({
  page: k.page,
  pageNumber: k.pageNumber,
  label: k.label,
  ...(k.sublabel !== undefined ? { sublabel: k.sublabel } : {}),
  ...(k.fnLabel !== undefined ? { fnLabel: k.fnLabel } : {}),
  width: k.width,
  binding: k.defaultBase,
});

const ansi2 = ansiRow(2);
const ansi3 = ansiRow(3);
const ansi4 = ansiRow(4);
const enter = find(ansi3, 5 * 16 + 5);

// Row 2: Tab(1.5u) Q-P [ ] then the top of ISO Enter (1.5u), PgDn.
const ROW_2 = layoutRow(2, [
  ...ansi2.filter((k) => k.slot !== ANSI_BACKSLASH_SLOT && k.label !== 'PGDN').map(toDef),
  { ...toDef(enter), width: U * 1.5, shape: 'iso-enter' as const },
  toDef(find(ansi2, 7 * 16 + 9)),
]);

// Row 3: Caps(1.75u) A-L ; ' then the ISO key (1u). The lower 1.25u of
// ISO Enter fills the rest; it belongs to the Enter key drawn in row 2.
const ROW_3 = layoutRow(3, [
  ...ansi3.filter((k) => k.slot !== enter.slot).map(toDef),
  {
    page: 6,
    pageNumber: 11,
    label: '#',
    sublabel: '~',
    binding: key(HID_NON_US_HASH),
  },
]);

// Row 4: LShift(1.25u), the fixed ISO key, then Z-/ RShift Up as on ANSI.
const lshift = find(ansi4, 4 * 16 + 9);
const ROW_4 = layoutRow(4, [
  { ...toDef(lshift), width: U * 1.25 },
  // Placeholder spacer: layoutRow advances col by width; it is removed below
  // and replaced by the FixedKey, which has no slot.
  { page: -1, pageNumber: -1, label: '', width: U, binding: key(0) },
  ...ansi4.filter((k) => k.slot !== lshift.slot).map(toDef),
]).filter((k) => k.page !== -1);

export const ND75_ISO: KeyboardLayoutDef = {
  id: 'iso',
  name: 'ISO',
  keys: [...ROW_0, ...ROW_1, ...ROW_2, ...ROW_3, ...ROW_4, ...ROW_5],
  fixedKeys: [
    {
      label: '<',
      sublabel: '>',
      row: 4,
      col: U * 1.25,
      width: U,
      usage: HID_NON_US_BACKSLASH,
      note:
        'No key index in the official configurator data (left Shift is 4.9, Z is 4.10). ' +
        'The firmware sends KEY_102ND (HID 0x64) for it; it cannot be read or remapped here.',
    },
  ],
  fRowGap: ND75_ANSI.fRowGap,
  screen: ND75_ANSI.screen,
  width: ND75_ANSI.width,
  height: ND75_ANSI.height,
};
