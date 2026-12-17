/**
 * Which physical layout to draw: ANSI (upstream default) or ISO.
 * Stored in localStorage so every view picks up the same choice.
 */

import { useEffect, useState } from 'react';
import { ND75_ANSI, type KeyboardLayoutDef } from './nd75-layout';
import { ND75_ISO } from './nd75-layout-iso';

export type LayoutVariant = 'ansi' | 'iso';

const STORAGE_KEY = 'control-room.layout-variant';
const EVENT = 'control-room:layout-variant';

export const LAYOUTS: Record<LayoutVariant, KeyboardLayoutDef> = {
  ansi: ND75_ANSI,
  iso: ND75_ISO,
};

function readVariant(): LayoutVariant {
  try {
    return localStorage.getItem(STORAGE_KEY) === 'iso' ? 'iso' : 'ansi';
  } catch {
    return 'ansi';
  }
}

export function setLayoutVariant(v: LayoutVariant): void {
  try {
    localStorage.setItem(STORAGE_KEY, v);
  } catch {
    // Storage unavailable: the choice lasts for this page only.
  }
  window.dispatchEvent(new CustomEvent(EVENT, { detail: v }));
}

/** Current layout variant and its definition; re-renders when it changes. */
export function useLayoutVariant(): {
  variant: LayoutVariant;
  layout: KeyboardLayoutDef;
  setVariant: (v: LayoutVariant) => void;
} {
  const [variant, setState] = useState<LayoutVariant>(readVariant);
  useEffect(() => {
    const onChange = (e: Event) => setState((e as CustomEvent<LayoutVariant>).detail);
    const onStorage = (e: StorageEvent) => {
      if (e.key === STORAGE_KEY) setState(readVariant());
    };
    window.addEventListener(EVENT, onChange);
    window.addEventListener('storage', onStorage);
    return () => {
      window.removeEventListener(EVENT, onChange);
      window.removeEventListener('storage', onStorage);
    };
  }, []);
  return { variant, layout: LAYOUTS[variant], setVariant: setLayoutVariant };
}
