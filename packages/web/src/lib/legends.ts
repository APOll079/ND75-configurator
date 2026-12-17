/**
 * Printed keycap legends per OS keyboard language.
 *
 * The keyboard sends HID usage codes (key positions); the operating system's
 * layout decides which character each code types. So legends are purely a
 * display choice: nothing here is written to the keyboard.
 *
 * Legends are keyed by HID usage. `label` is the unshifted character, `sublabel`
 * the shifted one, `altgr` the AltGr character where the layout has one.
 */

import { useEffect, useState } from 'react';
import type { PhysicalKey } from './nd75-layout';

export interface Legend {
  label: string;
  sublabel?: string;
  altgr?: string;
}

export type LegendSetId = 'us' | 'sv';

export interface LegendSet {
  id: LegendSetId;
  name: string;
  /** Overrides by HID usage; usages not listed keep the layout's US legend. */
  byUsage: Readonly<Record<number, Legend>>;
}

export const LEGENDS_US: LegendSet = { id: 'us', name: 'US', byUsage: {} };

/** Swedish and Finnish share the same layout. */
export const LEGENDS_SV: LegendSet = {
  id: 'sv',
  name: 'SV/FI',
  byUsage: {
    0x35: { label: '§', sublabel: '½' },
    0x1e: { label: '1', sublabel: '!' },
    0x1f: { label: '2', sublabel: '"', altgr: '@' },
    0x20: { label: '3', sublabel: '#', altgr: '£' },
    0x21: { label: '4', sublabel: '¤', altgr: '$' },
    0x22: { label: '5', sublabel: '%', altgr: '€' },
    0x23: { label: '6', sublabel: '&' },
    0x24: { label: '7', sublabel: '/', altgr: '{' },
    0x25: { label: '8', sublabel: '(', altgr: '[' },
    0x26: { label: '9', sublabel: ')', altgr: ']' },
    0x27: { label: '0', sublabel: '=', altgr: '}' },
    0x2d: { label: '+', sublabel: '?', altgr: '\\' },
    0x2e: { label: '´', sublabel: '`' },
    0x2f: { label: 'Å' },
    0x30: { label: '¨', sublabel: '^', altgr: '~' },
    0x33: { label: 'Ö' },
    0x34: { label: 'Ä' },
    0x32: { label: "'", sublabel: '*' },
    0x64: { label: '<', sublabel: '>', altgr: '|' },
    0x36: { label: ',', sublabel: ';' },
    0x37: { label: '.', sublabel: ':' },
    0x38: { label: '-', sublabel: '_' },
  },
};

export const LEGEND_SETS: Record<LegendSetId, LegendSet> = { us: LEGENDS_US, sv: LEGENDS_SV };

const STORAGE_KEY = 'control-room.legends';
const EVENT = 'control-room:legends';

function readLegends(): LegendSetId {
  try {
    return localStorage.getItem(STORAGE_KEY) === 'us' ? 'us' : 'sv';
  } catch {
    return 'sv';
  }
}

export function setLegendSet(id: LegendSetId): void {
  try {
    localStorage.setItem(STORAGE_KEY, id);
  } catch {
    // Storage unavailable: the choice lasts for this page only.
  }
  window.dispatchEvent(new CustomEvent(EVENT, { detail: id }));
}

/** Current legend set; re-renders when it changes. */
export function useLegendSet(): { legends: LegendSet; setLegends: (id: LegendSetId) => void } {
  const [id, setId] = useState<LegendSetId>(readLegends);
  useEffect(() => {
    const onChange = (e: Event) => setId((e as CustomEvent<LegendSetId>).detail);
    const onStorage = (e: StorageEvent) => {
      if (e.key === STORAGE_KEY) setId(readLegends());
    };
    window.addEventListener(EVENT, onChange);
    window.addEventListener('storage', onStorage);
    return () => {
      window.removeEventListener(EVENT, onChange);
      window.removeEventListener('storage', onStorage);
    };
  }, []);
  return { legends: LEGEND_SETS[id], setLegends: setLegendSet };
}

/** The legend printed on a key for a legend set (Ö, not ;, in SV/FI). */
export function printedLegend(
  k: PhysicalKey,
  legends: LegendSet
): { label: string; sublabel?: string | undefined } {
  return (k.defaultBase.page === 0 && legends.byUsage[k.defaultBase.usageLow]) || k;
}
