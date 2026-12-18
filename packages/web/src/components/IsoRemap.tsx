import { useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { encodeBinding, type KeyBinding } from '@control-room/protocol';
import { Button } from './Button';
import { bindingLabel, isUnbound } from '../lib/binding-label';
import {
  buildCatalog,
  COMBO_MODIFIERS,
  withModifiers,
  type CatalogEntry,
} from '../lib/key-catalog';
import { printedLegend, type LegendSet } from '../lib/legends';
import type { PhysicalKey } from '../lib/nd75-layout';

const hex = (bytes: readonly number[]) =>
  bytes.map((b) => b.toString(16).padStart(2, '0')).join(' ');

/** Side panel listing everything the key can be changed to. */
export function KeyPicker({
  k,
  layerName,
  current,
  legends,
  onPick,
  onClose,
}: {
  k: PhysicalKey;
  layerName: string;
  current: KeyBinding | undefined;
  legends: LegendSet;
  onPick: (binding: KeyBinding) => void;
  onClose: () => void;
}) {
  const groups = useMemo(() => buildCatalog(legends), [legends]);
  const [mods, setMods] = useState(0);
  const pick = (e: CatalogEntry) => onPick(withModifiers(e, mods));
  const modNames = COMBO_MODIFIERS.filter(([, bit]) => (mods & bit) !== 0).map(([n]) => n);
  const name = printedLegend(k, legends).label;

  return createPortal(
    <div className="fixed inset-0 z-40 bg-text-primary/20" onClick={onClose}>
      <aside
        className="absolute right-0 top-0 h-full w-full max-w-xl bg-ink-950 border-l border-ink-500 overflow-y-auto shadow-elevated"
        onClick={(e) => e.stopPropagation()}
        aria-label={`Change ${name}`}
      >
        <div className="sticky top-0 z-10 bg-ink-950 border-b border-ink-600 px-6 pt-5 pb-4">
          <div className="flex items-baseline justify-between gap-4">
            <h2 className="text-lg font-semibold">Change {name}</h2>
            <Button variant="ghost" size="sm" onClick={onClose}>
              Close
            </Button>
          </div>
          <p className="mt-1 text-sm text-text-secondary">
            {layerName} layer, slot {k.slot}. Right now it{' '}
            {current === undefined
              ? 'hasn\u2019t been read'
              : isUnbound(current)
                ? 'does its default'
                : `sends ${bindingLabel(current, legends)}`}
            .
          </p>
          <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm">
            <span className="text-text-muted">Hold with</span>
            {COMBO_MODIFIERS.map(([label, bit]) => (
              <label key={bit} className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  className="accent-text-primary"
                  checked={(mods & bit) !== 0}
                  onChange={() => setMods((m) => m ^ bit)}
                />
                {label}
              </label>
            ))}
          </div>
        </div>
        <div className="px-6 py-5 space-y-6">
          {groups.map((g) => {
            const usable = mods === 0 ? g.entries : g.entries.filter((e) => e.combinable);
            if (usable.length === 0) return null;
            return (
              <section key={g.name}>
                <h3 className="text-sm font-medium">{g.name}</h3>
                {g.note && <p className="text-sm text-text-muted">{g.note}</p>}
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {usable.map((e) => (
                    <button
                      key={e.id}
                      onClick={() => pick(e)}
                      title={e.note}
                      className="min-w-[2.5rem] h-9 px-2.5 rounded border border-ink-500 bg-ink-950 text-sm hover:border-text-primary hover:bg-ink-800"
                    >
                      {mods !== 0 ? [...modNames, e.label].join('+') : e.label}
                    </button>
                  ))}
                </div>
              </section>
            );
          })}
        </div>
      </aside>
    </div>,
    document.body
  );
}

export type WriteStatus =
  | { status: 'idle' }
  | { status: 'busy'; step: string }
  | { status: 'ok'; message: string }
  | { status: 'error'; message: string };

/** The exact change, shown before anything is written. */
export function ConfirmChange({
  title,
  layerName,
  k,
  fromBytes,
  to,
  legends,
  write,
  onConfirm,
  onCancel,
  onBackup,
}: {
  title: string;
  layerName: string;
  k: PhysicalKey;
  fromBytes: number[];
  to: KeyBinding | null;
  legends: LegendSet;
  write: WriteStatus;
  onConfirm: () => void;
  onCancel: () => void;
  onBackup: () => void;
}) {
  const toBytes = to ? encodeBinding(to) : null;
  const busy = write.status === 'busy';
  return (
    <div
      className="bg-ink-950 border border-ink-500 rounded-lg shadow-elevated p-6"
      role="dialog"
      aria-label={title}
    >
      <h2 className="text-lg font-semibold">{title}</h2>
      <p className="mt-1 text-sm text-text-secondary">
        {printedLegend(k, legends).label} on the {layerName.toLowerCase()} layer (slot {k.slot},
        page {k.page}, position {k.pageNumber})
      </p>
      <dl className="mt-4 grid grid-cols-[4rem,1fr] gap-y-1 text-sm">
        <dt className="text-text-muted">Now</dt>
        <dd className="font-mono">{hex(fromBytes)}</dd>
        <dt className="text-text-muted">New</dt>
        <dd>
          {toBytes ? (
            <>
              <span className="font-mono">{hex(toBytes)}</span>{' '}
              <span className="ml-3 font-medium">{bindingLabel(to!, legends)}</span>
            </>
          ) : (
            'the whole layer as it was before your last change'
          )}
        </dd>
      </dl>
      <p className="mt-4 text-sm text-text-muted leading-relaxed">
        The layer is read again first; if it changed since your last read, nothing is written. Only
        these 4 bytes change, and the result is read back to check. No firmware is flashed.
      </p>
      {write.status === 'busy' && <p className="mt-3 text-sm text-text-muted">{write.step}…</p>}
      {write.status === 'error' && <p className="mt-3 text-sm text-danger">{write.message}</p>}
      <div className="mt-5 flex flex-wrap items-center gap-2">
        <Button onClick={onConfirm} loading={busy}>
          Write to keyboard
        </Button>
        <Button variant="secondary" onClick={onBackup} disabled={busy}>
          Save backup first
        </Button>
        <Button variant="ghost" onClick={onCancel} disabled={busy}>
          Cancel
        </Button>
      </div>
    </div>
  );
}

/** Save both raw layers as JSON, including the official export's field names. */
export function downloadBackup(base: readonly Uint8Array[], fn: readonly Uint8Array[]): void {
  const asOfficial = (layer: readonly Uint8Array[]) =>
    layer.map((p) => Object.fromEntries(Array.from(p, (v, i) => [String(i), v])));
  const now = new Date();
  const data = {
    format: 'control-room/nd75-keymap-backup',
    version: 1,
    createdAt: now.toISOString(),
    note: 'Raw bytes read from the keyboard. keyboardJson / keyboardJson1 use the official export\u2019s layout (base / FN layer).',
    keyboardJson: asOfficial(base),
    keyboardJson1: asOfficial(fn),
  };
  const stamp = now.toISOString().slice(0, 16).replace(/[-:T]/g, '');
  const blob = new Blob([JSON.stringify(data, null, 1)], {
    type: 'application/json',
  });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = `nd75-keymap-backup-${stamp}.json`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
