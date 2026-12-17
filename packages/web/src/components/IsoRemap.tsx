import { useMemo, useState } from 'react';
import { encodeBinding, type KeyBinding } from '@control-room/protocol';
import { Button } from './Button';
import { Panel } from './Panel';
import { cn } from '../lib/utils';
import { bindingLabel, isUnbound } from '../lib/binding-label';
import { buildCatalog, COMBO_MODIFIERS, withModifiers, type CatalogEntry } from '../lib/key-catalog';
import { printedLegend, type LegendSet } from '../lib/legends';
import type { PhysicalKey } from '../lib/nd75-layout';

const hex = (bytes: readonly number[]) =>
  bytes.map((b) => b.toString(16).padStart(2, '0')).join(' ');

/** Bottom drawer listing everything the key can be changed to. */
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

  return (
    <div
      className="fixed inset-0 z-40 bg-slate-900/40 backdrop-blur-sm flex items-end justify-center"
      onClick={onClose}
    >
      <div
        className="w-full max-w-5xl bg-white rounded-t-xl border-t border-ink-500 max-h-[85vh] overflow-auto shadow-elevated"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="sticky top-0 z-10 bg-white/95 backdrop-blur-md border-b border-ink-600 px-6 py-4">
          <div className="flex items-center justify-between">
            <div>
              <div className="text-2xs tracking-widest uppercase text-text-muted">
                CHANGE // {layerName} LAYER // SLOT {k.slot.toString().padStart(3, '0')}
              </div>
              <div className="text-lg text-text-primary mt-1">
                {printedLegend(k, legends).label} now does:{' '}
                <span className="text-phosphor">
                  {current === undefined
                    ? 'not read'
                    : isUnbound(current)
                      ? 'its default (slot empty)'
                      : bindingLabel(current, legends)}
                </span>
              </div>
            </div>
            <Button variant="ghost" size="sm" onClick={onClose}>
              CLOSE
            </Button>
          </div>
          <div className="mt-3 flex flex-wrap items-center gap-2 text-2xs tracking-widest uppercase">
            <span className="text-text-muted">HOLD WITH (FOR COMBOS):</span>
            {COMBO_MODIFIERS.map(([label, bit]) => (
              <button
                key={bit}
                onClick={() => setMods((m) => m ^ bit)}
                aria-pressed={(mods & bit) !== 0}
                className={cn(
                  'h-8 px-3 border',
                  (mods & bit) !== 0
                    ? 'border-phosphor text-phosphor bg-phosphor/10'
                    : 'border-ink-400 text-text-muted hover:text-text-primary'
                )}
              >
                {label}
              </button>
            ))}
            {mods !== 0 && (
              <span className="text-text-faint normal-case tracking-normal">
                Applies to letters, numbers, symbols and other keyboard keys.
              </span>
            )}
          </div>
        </div>
        <div className="p-6">
          {groups.map((g) => (
            <div key={g.name} className="mb-6 last:mb-0">
              <div className="text-2xs tracking-widest uppercase text-text-muted mb-1">{g.name}</div>
              {g.note && <div className="text-2xs text-text-faint mb-2">{g.note}</div>}
              <div className="grid grid-cols-4 sm:grid-cols-6 md:grid-cols-10 gap-1.5">
                {g.entries.map((e) => (
                  <button
                    key={e.id}
                    onClick={() => pick(e)}
                    title={e.note}
                    className="h-10 px-1 border border-ink-400 text-xs text-text-secondary hover:border-phosphor hover:text-phosphor hover:bg-phosphor/5 transition-colors"
                  >
                    {mods !== 0 && e.combinable ? bindingLabel(withModifiers(e, mods), legends) : e.label}
                  </button>
                ))}
              </div>
            </div>
          ))}
        </div>
      </div>
    </div>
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
    <Panel padding="lg">
      <div className="text-2xs tracking-widest uppercase text-text-muted mb-2">{title}</div>
      <div className="text-sm text-text-primary">
        {layerName} layer · key <strong>{printedLegend(k, legends).label}</strong> · slot {k.slot} (page {k.page}, position {k.pageNumber})
      </div>
      <div className="mt-3 grid grid-cols-[auto,1fr] gap-x-4 gap-y-1 text-sm">
        <span className="text-text-muted">From</span>
        <span className="font-mono">{hex(fromBytes)}</span>
        <span className="text-text-muted">To</span>
        <span className="font-mono">
          {toBytes ? (
            <>
              {hex(toBytes)} <span className="font-sans text-phosphor">({bindingLabel(to!, legends)})</span>
            </>
          ) : (
            'the whole layer as it was before your last change'
          )}
        </span>
      </div>
      <p className="mt-3 text-xs text-text-secondary leading-relaxed">
        The app reads this layer again, checks it hasn't changed since your last read, changes only these 4
        bytes, writes the layer, then reads it back to check. Nothing else on the keyboard is touched, and no
        firmware is flashed.
      </p>
      {write.status === 'busy' && <p className="mt-3 text-xs text-text-muted">{write.step}…</p>}
      {write.status === 'error' && <p className="mt-3 text-xs text-danger">{write.message}</p>}
      <div className="mt-4 flex flex-wrap gap-2">
        <Button onClick={onConfirm} loading={busy}>
          WRITE TO KEYBOARD
        </Button>
        <Button variant="secondary" onClick={onBackup} disabled={busy}>
          DOWNLOAD BACKUP FIRST
        </Button>
        <Button variant="ghost" onClick={onCancel} disabled={busy}>
          CANCEL
        </Button>
      </div>
    </Panel>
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
  const blob = new Blob([JSON.stringify(data, null, 1)], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = `nd75-keymap-backup-${stamp}.json`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
