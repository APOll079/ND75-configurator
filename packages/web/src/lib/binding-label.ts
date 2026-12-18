/**
 * Short display labels for KeyBindings read back from the keyboard.
 */

import {
  CONSUMER,
  KEY,
  KeyPage,
  MOUSE,
  Modifier,
  SYSTEM,
  type KeyBinding,
} from '@control-room/protocol';
import type { LegendSet } from './legends';

const KEY_NAMES: Record<number, string> = {
  [KEY.Num1]: '1', [KEY.Num2]: '2', [KEY.Num3]: '3', [KEY.Num4]: '4', [KEY.Num5]: '5',
  [KEY.Num6]: '6', [KEY.Num7]: '7', [KEY.Num8]: '8', [KEY.Num9]: '9', [KEY.Num0]: '0',
  [KEY.Enter]: 'ENTER', [KEY.Escape]: 'ESC', [KEY.Backspace]: 'BKSP', [KEY.Tab]: 'TAB',
  [KEY.Space]: 'SPACE', [KEY.Minus]: '-', [KEY.Equal]: '=', [KEY.LeftBracket]: '[',
  [KEY.RightBracket]: ']', [KEY.Backslash]: '\\', 0x32: '#', [KEY.Semicolon]: ';',
  [KEY.Quote]: "'", [KEY.Grave]: '`', [KEY.Comma]: ',', [KEY.Period]: '.',
  [KEY.Slash]: '/', [KEY.CapsLock]: 'CAPS', [KEY.PrintScreen]: 'PRTSC',
  [KEY.ScrollLock]: 'SCRLK', [KEY.Pause]: 'PAUSE', [KEY.Insert]: 'INS', [KEY.Home]: 'HOME',
  [KEY.PageUp]: 'PGUP', [KEY.Delete]: 'DEL', [KEY.End]: 'END', [KEY.PageDown]: 'PGDN',
  [KEY.Right]: '→', [KEY.Left]: '←', [KEY.Down]: '↓', [KEY.Up]: '↑',
  0x64: '<', 0x65: 'MENU',
  [KEY.LeftCtrl]: 'CTRL', [KEY.LeftShift]: 'SHIFT', [KEY.LeftAlt]: 'ALT', [KEY.LeftWin]: 'WIN',
  [KEY.RightCtrl]: 'RCTRL', [KEY.RightShift]: 'RSHIFT', [KEY.RightAlt]: 'ALTGR',
  [KEY.RightWin]: 'RWIN',
};
for (const [name, code] of Object.entries(KEY)) {
  if (/^[A-Z]$/.test(name) || /^F\d+$/.test(name)) KEY_NAMES[code] = name;
}
// F13-F24 are standard HID usages 0x68-0x73.
for (let i = 0; i < 12; i++) KEY_NAMES[0x68 + i] = `F${13 + i}`;
// Numpad.
Object.assign(KEY_NAMES, {
  [KEY.NumLock]: 'NUMLK', [KEY.NumpadDivide]: 'NUM /', [KEY.NumpadMultiply]: 'NUM *',
  [KEY.NumpadMinus]: 'NUM -', [KEY.NumpadPlus]: 'NUM +', [KEY.NumpadEnter]: 'NUM ENT',
  [KEY.NumpadDot]: 'NUM .',
});
for (let i = 0; i < 10; i++) KEY_NAMES[KEY.Numpad1 + i] = `NUM ${(i + 1) % 10}`;

const MOD_NAMES: [number, string][] = [
  [Modifier.CtrlL, 'CTRL'], [Modifier.ShiftL, 'SHIFT'], [Modifier.AltL, 'ALT'],
  [Modifier.WinL, 'WIN'], [Modifier.CtrlR, 'RCTRL'], [Modifier.ShiftR, 'RSHIFT'],
  [Modifier.AltR, 'ALTGR'], [Modifier.WinR, 'RWIN'],
];

const CONSUMER_NAMES: Record<string, string> = {
  VolumeUp: 'VOL+', VolumeDown: 'VOL-', Mute: 'MUTE', Stop: 'STOP',
  PreviousTrack: 'PREV', NextTrack: 'NEXT', PlayPause: 'PLAY', Favorites: 'FAV',
  Forward: 'FWD', Back: 'BACK', Refresh: 'RFSH', BrowserHome: 'WWW', Search: 'SRCH',
  LaunchComputer: 'PC', LaunchMediaPlayer: 'MEDIA', Calculator: 'CALC', Mail: 'MAIL',
};

const hex = (n: number) => `0x${n.toString(16).padStart(2, '0')}`;

/** Whether a binding is empty (the firmware does nothing / uses its default). */
export function isUnbound(b: KeyBinding): boolean {
  return b.usageLow === 0 && b.usageHigh === 0 && (b.modifiers ?? 0) === 0;
}

/**
 * Compact label, e.g. "A", "ALTGR", "CTRL+C", "VOL+", "0x87". With a legend
 * set, character keys use that language's legend (0x33 is "Ö" in Swedish).
 */
export function bindingLabel(b: KeyBinding, legends?: LegendSet): string {
  if (isUnbound(b)) return '—';
  switch (b.page) {
    case KeyPage.Keyboard: {
      const mods = MOD_NAMES.filter(([bit]) => ((b.modifiers ?? 0) & bit) !== 0).map(
        ([, n]) => n
      );
      if (b.usageLow === 0) return mods.join('+');
      const base = legends?.byUsage[b.usageLow]?.label ?? KEY_NAMES[b.usageLow] ?? hex(b.usageLow);
      return [...mods, base].join('+');
    }
    case KeyPage.Consumer:
    case KeyPage.System: {
      for (const [name, u] of Object.entries(CONSUMER)) {
        if (u.low === b.usageLow && u.high === b.usageHigh) return CONSUMER_NAMES[name] ?? name;
      }
      for (const [name, u] of Object.entries(SYSTEM)) {
        if (u.low === b.usageLow && u.high === b.usageHigh) return name.toUpperCase();
      }
      return `CC ${hex(b.usageHigh)}${hex(b.usageLow).slice(2)}`;
    }
    case KeyPage.Mouse: {
      const m = Object.entries(MOUSE).find(([, v]) => v === b.usageLow);
      return m ? `M-${m[0].toUpperCase()}` : `MOUSE ${hex(b.usageLow)}`;
    }
    default:
      return '?';
  }
}

/** Raw description for the detail panel, e.g. "keyboard 0x04 mod 0x40". */
export function bindingRaw(b: KeyBinding): string {
  const page =
    b.page === KeyPage.Keyboard ? 'keyboard' : b.page === KeyPage.Mouse ? 'mouse' : 'consumer';
  const mod = b.modifiers ? ` mod ${hex(b.modifiers)}` : '';
  return b.page === KeyPage.Keyboard || b.page === KeyPage.Mouse
    ? `${page} ${hex(b.usageLow)}${mod}`
    : `${page} ${hex(b.usageHigh)}${hex(b.usageLow).slice(2)}`;
}
