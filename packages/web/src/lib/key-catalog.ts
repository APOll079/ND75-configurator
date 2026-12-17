/**
 * Everything a key can be changed to, grouped for the picker.
 *
 * Sources: the official configurator's keycode catalog as recorded in
 * docs/ND75_PROTOCOL_SPEC.md and the comments in protocol/keycodes.ts, plus
 * standard USB HID keyboard usages that a HID keyboard passes straight to the
 * computer (ISO keys, F13-F24, numpad, Menu).
 *
 * Left out on purpose:
 * - Power / Sleep / Wake: their wire format is unconfirmed; a wrong one could
 *   power off the computer.
 * - FN-layer functions (BT1-5, RGB effect/color/brightness/speed): their wire
 *   format is unknown.
 * - Fn itself: remapping it could lock you out of the FN layer.
 */

import {
  CONSUMER,
  KEY,
  MOUSE,
  Modifier,
  consumer,
  key,
  mouse,
  unbound,
  type KeyBinding,
} from '@control-room/protocol';
import { bindingLabel } from './binding-label';
import type { LegendSet } from './legends';

export interface CatalogEntry {
  id: string;
  /** Label for the picker button, in the chosen legend language. */
  label: string;
  binding: KeyBinding;
  /** True when Ctrl/Shift/Alt/Win can be added (plain keyboard keys). */
  combinable: boolean;
  /** Shown as a tooltip. */
  note?: string;
}

export interface CatalogGroup {
  name: string;
  note?: string;
  entries: CatalogEntry[];
}

const kb = (id: string, code: number, label?: string, note?: string) => ({ id, code, label, note });

/** Modifiers, stored the way the official tool does (modifier byte, no key). */
const MODIFIERS: [string, number][] = [
  ['Ctrl', Modifier.CtrlL],
  ['Shift', Modifier.ShiftL],
  ['Alt', Modifier.AltL],
  ['Win', Modifier.WinL],
  ['Right Ctrl', Modifier.CtrlR],
  ['Right Shift', Modifier.ShiftR],
  ['AltGr', Modifier.AltR],
  ['Right Win', Modifier.WinR],
];

/** Modifiers offered for combos (e.g. Ctrl+C). */
export const COMBO_MODIFIERS: [string, number][] = [
  ['Ctrl', Modifier.CtrlL],
  ['Shift', Modifier.ShiftL],
  ['Alt', Modifier.AltL],
  ['Win', Modifier.WinL],
  ['AltGr', Modifier.AltR],
];

const range = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => from + i);

export function buildCatalog(legends: LegendSet): CatalogGroup[] {
  const keyEntry = (code: number, id: string, label?: string, note?: string): CatalogEntry => ({
    id,
    label: label ?? bindingLabel(key(code), legends),
    binding: key(code),
    combinable: true,
    ...(note ? { note } : {}),
  });

  return [
    {
      name: 'Letters',
      entries: range(KEY.A, KEY.Z).map((c) => keyEntry(c, `k${c}`)),
    },
    {
      name: 'Numbers',
      entries: range(KEY.Num1, KEY.Num0).map((c) => keyEntry(c, `k${c}`)),
    },
    {
      name: 'Symbols',
      note: 'Labels follow your legend setting; the OS keyboard layout decides the character.',
      entries: [
        kb('k53', 0x35), kb('k45', 0x2d), kb('k46', 0x2e), kb('k47', 0x2f), kb('k48', 0x30),
        kb('k49', 0x31, undefined, 'ANSI backslash key'),
        kb('k51', 0x33), kb('k52', 0x34),
        kb('k50', 0x32, undefined, 'ISO key next to Enter'),
        kb('k54', 0x36), kb('k55', 0x37), kb('k56', 0x38),
        kb('k100', 0x64, undefined, 'ISO key left of Z'),
      ].map((e) => keyEntry(e.code, e.id, e.label, e.note)),
    },
    {
      name: 'Editing',
      entries: [
        keyEntry(KEY.Escape, 'esc', 'Esc'),
        keyEntry(KEY.Tab, 'tab', 'Tab'),
        keyEntry(KEY.CapsLock, 'caps', 'Caps Lock'),
        keyEntry(KEY.Space, 'space', 'Space'),
        keyEntry(KEY.Enter, 'enter', 'Enter'),
        keyEntry(KEY.Backspace, 'bksp', 'Backspace'),
        keyEntry(KEY.Delete, 'del', 'Delete'),
        keyEntry(KEY.Insert, 'ins', 'Insert'),
        keyEntry(0x65, 'menu', 'Menu', 'Context menu key'),
      ],
    },
    {
      name: 'Navigation',
      entries: [
        keyEntry(KEY.Home, 'home', 'Home'),
        keyEntry(KEY.End, 'end', 'End'),
        keyEntry(KEY.PageUp, 'pgup', 'Page Up'),
        keyEntry(KEY.PageDown, 'pgdn', 'Page Down'),
        keyEntry(KEY.Up, 'up', '↑'),
        keyEntry(KEY.Down, 'down', '↓'),
        keyEntry(KEY.Left, 'left', '←'),
        keyEntry(KEY.Right, 'right', '→'),
        keyEntry(KEY.PrintScreen, 'prtsc', 'Print Screen'),
        keyEntry(KEY.ScrollLock, 'scrlk', 'Scroll Lock'),
        keyEntry(KEY.Pause, 'pause', 'Pause'),
      ],
    },
    {
      name: 'F1–F12',
      entries: range(KEY.F1, KEY.F12).map((c, i) => keyEntry(c, `f${i + 1}`, `F${i + 1}`)),
    },
    {
      name: 'F13–F24',
      note: 'Standard USB codes, not in Chilkey\u2019s own list. Handy for desktop shortcuts.',
      entries: range(0x68, 0x73).map((c, i) => keyEntry(c, `f${i + 13}`, `F${i + 13}`)),
    },
    {
      name: 'Modifiers',
      note: 'Stored as a modifier byte, the same way the official tool stores AltGr.',
      entries: MODIFIERS.map(([label, bit]) => ({
        id: `mod${bit}`,
        label,
        binding: key(0, bit),
        combinable: false,
      })),
    },
    {
      name: 'Numpad',
      entries: [
        keyEntry(KEY.NumLock, 'numlk', 'Num Lock'),
        keyEntry(KEY.NumpadDivide, 'np/', 'Num /'),
        keyEntry(KEY.NumpadMultiply, 'np*', 'Num *'),
        keyEntry(KEY.NumpadMinus, 'np-', 'Num −'),
        keyEntry(KEY.NumpadPlus, 'np+', 'Num +'),
        keyEntry(KEY.NumpadEnter, 'npent', 'Num Enter'),
        ...range(KEY.Numpad1, KEY.Numpad0).map((c, i) =>
          keyEntry(c, `np${(i + 1) % 10}`, `Num ${(i + 1) % 10}`)
        ),
        keyEntry(KEY.NumpadDot, 'np.', 'Num .'),
      ],
    },
    {
      name: 'Media',
      entries: [
        ['Play/pause', CONSUMER.PlayPause],
        ['Next track', CONSUMER.NextTrack],
        ['Previous track', CONSUMER.PreviousTrack],
        ['Stop', CONSUMER.Stop],
        ['Mute', CONSUMER.Mute],
        ['Volume up', CONSUMER.VolumeUp],
        ['Volume down', CONSUMER.VolumeDown],
      ].map(([label, u]) => ({
        id: `cc-${label}`,
        label: label as string,
        binding: consumer(u as { low: number; high: number }),
        combinable: false,
      })),
    },
    {
      name: 'Browser and apps',
      entries: [
        ['Back', CONSUMER.Back],
        ['Forward', CONSUMER.Forward],
        ['Refresh', CONSUMER.Refresh],
        ['Favourites', CONSUMER.Favorites],
        ['Browser home', CONSUMER.BrowserHome],
        ['Search', CONSUMER.Search],
        ['Mail', CONSUMER.Mail],
        ['Calculator', CONSUMER.Calculator],
        ['My computer', CONSUMER.LaunchComputer],
        ['Media player', CONSUMER.LaunchMediaPlayer],
      ].map(([label, u]) => ({
        id: `cc-${label}`,
        label: label as string,
        binding: consumer(u as { low: number; high: number }),
        combinable: false,
      })),
    },
    {
      name: 'Mouse',
      entries: [
        ['Left click', MOUSE.Left],
        ['Right click', MOUSE.Right],
        ['Middle click', MOUSE.Middle],
        ['Back button', MOUSE.Button4],
        ['Forward button', MOUSE.Button5],
      ].map(([label, b]) => ({
        id: `m-${label}`,
        label: label as string,
        binding: mouse(b as number),
        combinable: false,
      })),
    },
    {
      name: 'Other',
      entries: [
        {
          id: 'empty',
          label: 'Default (empty slot)',
          binding: unbound(),
          combinable: false,
          note: 'Writes 00 00 00 00. Your export stores unchanged keys this way, so this most likely means "firmware default".',
        },
      ],
    },
  ];
}

/** Apply combo modifiers to a plain keyboard binding. */
export function withModifiers(entry: CatalogEntry, modifiers: number): KeyBinding {
  if (!entry.combinable || modifiers === 0) return entry.binding;
  return key(entry.binding.usageLow, modifiers);
}
