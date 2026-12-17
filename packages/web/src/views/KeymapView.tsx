import { useMemo, useState } from 'react';
import {
  type ND75Device,
  LAYER,
  KEY,
  CONSUMER,
  key,
  consumer,
  type KeyBinding,
  type Keymap,
  type Layer,
  decodeKeymap,
  encodeBinding,
  readSlotBytes,
  rawLayerProblems,
  patchSlot,
  changedSlots,
} from '@control-room/protocol';
import { Panel } from '../components/Panel';
import { Button } from '../components/Button';
import { SectionHeader } from '../components/SectionHeader';
import { KeyboardLayout } from '../components/KeyboardLayout';
import { ConfirmChange, KeyPicker, downloadBackup, type WriteStatus } from '../components/IsoRemap';
import { type PhysicalKey } from '../lib/nd75-layout';
import { useLayoutVariant, type LayoutVariant } from '../lib/layout-variant';
import { bindingLabel, bindingRaw, isUnbound } from '../lib/binding-label';
import { printedLegend, useLegendSet, type LegendSet, type LegendSetId } from '../lib/legends';
import { cn } from '../lib/utils';

interface KeymapViewProps {
  device: ND75Device;
}

interface KeyOption {
  label: string;
  group: string;
  build: () => KeyBinding;
}

const KEY_OPTIONS: KeyOption[] = [
  // Letters
  ...Object.entries(KEY)
    .filter(([k]) => /^[A-Z]$/.test(k))
    .map(([k, v]) => ({
      label: k,
      group: 'LETTERS',
      build: () => key(v),
    })),
  // Numbers
  ...['Num1', 'Num2', 'Num3', 'Num4', 'Num5', 'Num6', 'Num7', 'Num8', 'Num9', 'Num0'].map((n, i) => ({
    label: (i + 1) % 10 === 0 ? '0' : `${(i + 1) % 10}`,
    group: 'NUMBERS',
    build: () => key((KEY as never)[n]),
  })),
  // F keys
  ...['F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12'].map((f) => ({
    label: f,
    group: 'FUNCTION',
    build: () => key((KEY as never)[f]),
  })),
  // Modifiers
  { label: 'CTRL', group: 'MODIFIERS', build: () => key(KEY.LeftCtrl) },
  { label: 'SHIFT', group: 'MODIFIERS', build: () => key(KEY.LeftShift) },
  { label: 'ALT', group: 'MODIFIERS', build: () => key(KEY.LeftAlt) },
  { label: 'CMD/WIN', group: 'MODIFIERS', build: () => key(KEY.LeftWin) },
  // Navigation
  { label: 'ESC', group: 'NAV', build: () => key(KEY.Escape) },
  { label: 'TAB', group: 'NAV', build: () => key(KEY.Tab) },
  { label: 'ENTER', group: 'NAV', build: () => key(KEY.Enter) },
  { label: 'SPACE', group: 'NAV', build: () => key(KEY.Space) },
  { label: 'BKSP', group: 'NAV', build: () => key(KEY.Backspace) },
  { label: 'DEL', group: 'NAV', build: () => key(KEY.Delete) },
  { label: 'HOME', group: 'NAV', build: () => key(KEY.Home) },
  { label: 'END', group: 'NAV', build: () => key(KEY.End) },
  { label: 'PGUP', group: 'NAV', build: () => key(KEY.PageUp) },
  { label: 'PGDN', group: 'NAV', build: () => key(KEY.PageDown) },
  { label: '↑', group: 'NAV', build: () => key(KEY.Up) },
  { label: '↓', group: 'NAV', build: () => key(KEY.Down) },
  { label: '←', group: 'NAV', build: () => key(KEY.Left) },
  { label: '→', group: 'NAV', build: () => key(KEY.Right) },
  // Media (this is the gold — Fn+F10/F11/F12 mapped to single keys)
  { label: 'VOL +', group: 'MEDIA', build: () => consumer(CONSUMER.VolumeUp) },
  { label: 'VOL -', group: 'MEDIA', build: () => consumer(CONSUMER.VolumeDown) },
  { label: 'MUTE', group: 'MEDIA', build: () => consumer(CONSUMER.Mute) },
  { label: 'PREV', group: 'MEDIA', build: () => consumer(CONSUMER.PreviousTrack) },
  { label: 'NEXT', group: 'MEDIA', build: () => consumer(CONSUMER.NextTrack) },
  { label: 'STOP', group: 'MEDIA', build: () => consumer(CONSUMER.Stop) },
  // Browser
  { label: 'BACK', group: 'BROWSER', build: () => consumer(CONSUMER.Back) },
  { label: 'FWD', group: 'BROWSER', build: () => consumer(CONSUMER.Forward) },
  { label: 'REFRESH', group: 'BROWSER', build: () => consumer(CONSUMER.Refresh) },
  { label: 'FAV', group: 'BROWSER', build: () => consumer(CONSUMER.Favorites) },
];

type ReadState =
  | { status: 'idle' }
  | { status: 'reading' }
  | {
      status: 'ok';
      base: Keymap;
      fn: Keymap;
      /** Raw packets as read, used for byte-exact writes. */
      rawBase: Uint8Array[];
      rawFn: Uint8Array[];
      at: Date;
    }
  | { status: 'error'; message: string };

/** Slot of the Fn key; never remapped here, or the FN layer could be lost. */
const FN_SLOT = 6 * 16 + 0;

type Pending =
  | { kind: 'change'; layer: Layer; k: PhysicalKey; to: KeyBinding }
  | { kind: 'undo'; layer: Layer; k: PhysicalKey; before: Uint8Array[] };

const sameBinding = (a: KeyBinding, b: KeyBinding) =>
  a.page === b.page &&
  a.usageLow === b.usageLow &&
  a.usageHigh === b.usageHigh &&
  (a.modifiers ?? 0) === (b.modifiers ?? 0);

export function KeymapView({ device }: KeymapViewProps) {
  const [layer, setLayer] = useState<0 | 1>(LAYER.BASE);
  const [selected, setSelected] = useState<PhysicalKey | null>(null);
  // Local labeled-overrides for visual feedback. Real read/write to come.
  const [overrides, setOverrides] = useState<Record<number, string>>({});
  const { variant, layout, setVariant } = useLayoutVariant();
  const { legends, setLegends } = useLegendSet();
  const readOnly = variant === 'iso';
  const [read, setRead] = useState<ReadState>({ status: 'idle' });
  const [picking, setPicking] = useState(false);
  const [pending, setPending] = useState<Pending | null>(null);
  const [write, setWrite] = useState<WriteStatus>({ status: 'idle' });
  const [undo, setUndo] = useState<{ layer: Layer; k: PhysicalKey; before: Uint8Array[] } | null>(null);

  // Read both layers. This only sends read commands (0x10 / 0x26); it never
  // writes the keymap or flashes anything.
  const readFromDevice = async (): Promise<boolean> => {
    setRead({ status: 'reading' });
    try {
      const rawBase = await device.readKeymapRaw(LAYER.BASE);
      const rawFn = await device.readKeymapRaw(LAYER.FN);
      setRead({
        status: 'ok',
        base: decodeKeymap(rawBase),
        fn: decodeKeymap(rawFn),
        rawBase,
        rawFn,
        at: new Date(),
      });
      return true;
    } catch (err) {
      setRead({
        status: 'error',
        message: err instanceof Error ? err.message : 'Unknown read error',
      });
      return false;
    }
  };

  const deviceMap = read.status === 'ok' ? (layer === LAYER.BASE ? read.base : read.fn) : null;
  const rawOf = (l: Layer) => (read.status === 'ok' ? (l === LAYER.BASE ? read.rawBase : read.rawFn) : null);
  const layerName = (l: Layer) => (l === LAYER.BASE ? 'BASE' : 'FN');
  const rawProblems = read.status === 'ok' ? rawLayerProblems(rawOf(layer)!) : [];

  // Write one change (or an undo) byte-exactly: re-read, check nothing changed
  // since the last read, patch, write, read back and compare.
  const runWrite = async (p: Pending) => {
    const stored = rawOf(p.layer);
    if (!stored || read.status !== 'ok') return;
    try {
      setWrite({ status: 'busy', step: 'Reading the layer again' });
      const fresh = await device.readKeymapRaw(p.layer);
      if (changedSlots(stored, fresh).length > 0) {
        throw new Error('The keyboard changed since your last read. Click READ FROM DEVICE, then try again.');
      }
      const problems = rawLayerProblems(fresh);
      if (problems.length > 0) {
        throw new Error(`Not writing: the layer read back looks wrong (${problems.join('; ')}).`);
      }
      const target =
        p.kind === 'change' ? patchSlot(fresh, p.k.slot, encodeBinding(p.to)) : p.before;
      setWrite({ status: 'busy', step: 'Writing' });
      await device.writeKeymapRaw(p.layer, target);
      setWrite({ status: 'busy', step: 'Reading back to check' });
      const after = await device.readKeymapRaw(p.layer);
      setRead((r) =>
        r.status === 'ok'
          ? p.layer === LAYER.BASE
            ? { ...r, rawBase: after, base: decodeKeymap(after) }
            : { ...r, rawFn: after, fn: decodeKeymap(after) }
          : r
      );
      setUndo(p.kind === 'change' ? { layer: p.layer, k: p.k, before: fresh } : null);
      const mismatch = changedSlots(target, after);
      if (mismatch.length > 0) {
        setWrite({
          status: 'error',
          message: `Written, but the keyboard reads back differently at slot(s) ${mismatch.join(', ')}. The view now shows what the keyboard has.`,
        });
      } else {
        setWrite({
          status: 'ok',
          message:
            p.kind === 'change'
              ? `${layerName(p.layer)} layer: ${printedLegend(p.k, legends).label} is now ${bindingLabel(p.to, legends)}. Checked by reading it back.`
              : `${layerName(p.layer)} layer restored to how it was before the last change. Checked by reading it back.`,
        });
      }
      setPending(null);
    } catch (err) {
      setWrite({ status: 'error', message: err instanceof Error ? err.message : 'Unknown write error' });
    }
  };

  // Labels from the keyboard: an empty slot keeps its printed legend (the
  // firmware's default); on the base layer, only differences are relabeled.
  const deviceLabels = useMemo(() => {
    if (!deviceMap) return {};
    const out: Record<number, string> = {};
    for (const k of layout.keys) {
      const b = deviceMap[k.slot];
      if (!b || isUnbound(b)) continue;
      if (layer === LAYER.BASE && sameBinding(b, k.defaultBase)) continue;
      out[k.slot] = bindingLabel(b, legends);
    }
    return out;
  }, [deviceMap, layout, layer, legends]);

  const labelOverrides = readOnly ? deviceLabels : { ...deviceLabels, ...overrides };
  const backup = () => read.status === 'ok' && downloadBackup(read.rawBase, read.rawFn);

  const handleKeyPick = (option: KeyOption) => {
    if (!selected) return;
    setOverrides((prev) => ({ ...prev, [selected.slot]: option.label }));
    setSelected(null);
  };

  return (
    <div className="p-6 lg:p-8 space-y-8">
      <SectionHeader
        index="01"
        label="KEYMAP"
        subtitle={
          readOnly
            ? 'ISO layout. Click a key to change it. The keymap is read from your keyboard first, and every change is shown byte by byte before anything is written.'
            : "Click any key to remap it. Switch between the base layer and the FN layer with the toggle. Push the whole map to your keyboard when you're ready."
        }
        action={
          <div className="flex items-center gap-2">
            <VariantToggle
              variant={variant}
              onChange={(v) => {
                setVariant(v);
                setSelected(null);
              }}
            />
            <LegendToggle value={legends.id} onChange={setLegends} />
            <LayerToggle layer={layer} onChange={setLayer} />
            <Button
              variant="secondary"
              size="md"
              onClick={readFromDevice}
              loading={read.status === 'reading'}
            >
              READ FROM DEVICE
            </Button>
            {readOnly && read.status === 'ok' && (
              <Button variant="secondary" size="md" onClick={backup}>
                BACKUP
              </Button>
            )}
            {!readOnly && (
              <Button size="md" disabled={Object.keys(overrides).length === 0}>
                PUSH MAP
              </Button>
            )}
          </div>
        }
      />

      <Panel padding="lg">
        <div className="mb-4 flex items-center justify-between text-2xs tracking-widest uppercase">
          <span className="text-text-muted">
            LAYER <span className="text-phosphor">{layer === 0 ? 'BASE' : 'FN'}</span>
          </span>
          {readOnly ? (
            <span className="text-text-muted">
              {layout.name} ·{' '}
              {read.status === 'ok' ? (
                <>
                  READ <span className="text-phosphor">{read.at.toLocaleTimeString()}</span>
                </>
              ) : read.status === 'error' ? (
                <span className="text-danger">READ FAILED</span>
              ) : (
                'NOT READ YET'
              )}
            </span>
          ) : (
            <span className="text-text-muted">
              REMAPPED <span className="text-phosphor">{Object.keys(overrides).length}</span> / {layout.keys.length}
            </span>
          )}
        </div>
        <KeyboardLayout
          layout={layout}
          legends={legends}
          selectedSlot={selected?.slot ?? null}
          labelOverrides={labelOverrides}
          fnLayerActive={layer === LAYER.FN}
          onKeySelect={async (k) => {
            if (write.status === 'busy' || read.status === 'reading') return;
            setSelected(k);
            setPending(null);
            setWrite({ status: 'idle' });
            if (!readOnly || k.slot === FN_SLOT) return;
            // Like the ANSI view: a click opens the key menu. The ISO view needs
            // the keyboard's current bytes first, so read if that hasn't happened.
            if (read.status !== 'ok' && !(await readFromDevice())) return;
            setPicking(true);
          }}
        />
        {read.status === 'error' && (
          <p className="mt-4 text-xs text-danger">Couldn't read the keymap: {read.message}</p>
        )}
        {layout.fixedKeys.length > 0 && (
          <ul className="mt-4 space-y-1 text-2xs text-text-faint">
            {layout.fixedKeys.map((f) => (
              <li key={`${f.row}-${f.col}`}>
                <span className="text-text-muted">DASHED KEY {f.label}{f.sublabel}:</span> {f.note}
              </li>
            ))}
          </ul>
        )}
      </Panel>

      {/* Result of the last write, and undo */}
      {readOnly && !pending && (write.status === 'ok' || write.status === 'error') && (
        <Panel padding="md">
          <p className={cn('text-sm', write.status === 'ok' ? 'text-phosphor-dim' : 'text-danger')}>
            {write.message}
          </p>
          {undo && (
            <div className="mt-3">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  setWrite({ status: 'idle' });
                  setPending({ kind: 'undo', ...undo });
                }}
              >
                UNDO LAST CHANGE
              </Button>
            </div>
          )}
        </Panel>
      )}

      {/* Confirm the exact bytes before writing */}
      {readOnly && pending && (
        <div className="fixed inset-0 z-40 bg-slate-900/40 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="w-full max-w-2xl">
        <ConfirmChange
          title={pending.kind === 'change' ? 'CONFIRM CHANGE' : 'CONFIRM UNDO'}
          layerName={layerName(pending.layer)}
          k={pending.k}
          fromBytes={readSlotBytes(rawOf(pending.layer)!, pending.k.slot)}
          to={pending.kind === 'change' ? pending.to : null}
          legends={legends}
          write={write}
          onConfirm={() => runWrite(pending)}
          onCancel={() => {
            setPending(null);
            setWrite({ status: 'idle' });
          }}
          onBackup={backup}
        />
          </div>
        </div>
      )}

      {/* Key details (ISO view) */}
      {readOnly && selected && !pending && !picking && (
        <KeyDetails
          k={selected}
          legends={legends}
          base={read.status === 'ok' ? read.base[selected.slot] : undefined}
          fn={read.status === 'ok' ? read.fn[selected.slot] : undefined}
          onClose={() => setSelected(null)}
          change={
            read.status !== 'ok'
              ? { disabled: 'Click READ FROM DEVICE first.' }
              : selected.slot === FN_SLOT
                ? { disabled: 'The Fn key can\u2019t be changed here, so you can\u2019t lose the FN layer.' }
                : rawProblems.length > 0
                  ? { disabled: `Changes are off: the layer read looks wrong (${rawProblems.join('; ')}).` }
                  : { layerName: layerName(layer), onClick: () => setPicking(true) }
          }
        />
      )}

      {readOnly && picking && selected && (
        <KeyPicker
          k={selected}
          layerName={layerName(layer)}
          current={deviceMap?.[selected.slot]}
          legends={legends}
          onClose={() => {
            setPicking(false);
            setSelected(null);
          }}
          onPick={(to) => {
            setPicking(false);
            setSelected(null);
            setWrite({ status: 'idle' });
            setPending({ kind: 'change', layer, k: selected, to });
          }}
        />
      )}

      {/* Key picker drawer */}
      {!readOnly && selected && (
        <div
          className="fixed inset-0 z-40 bg-slate-900/40 backdrop-blur-sm flex items-end justify-center"
          onClick={() => setSelected(null)}
        >
          <div
            className="w-full max-w-5xl bg-white rounded-t-xl border-t border-ink-500 max-h-[80vh] overflow-auto shadow-elevated"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="sticky top-0 bg-white/95 backdrop-blur-md border-b border-ink-600 px-6 py-4 flex items-center justify-between">
              <div>
                <div className="text-2xs tracking-widest uppercase text-text-muted">
                  REMAP // SLOT {selected.slot.toString().padStart(3, '0')}
                </div>
                <div className="text-lg text-text-primary mt-1">
                  Currently: <span className="text-phosphor">{overrides[selected.slot] ?? selected.label}</span>
                </div>
              </div>
              <Button variant="ghost" size="sm" onClick={() => setSelected(null)}>
                CLOSE
              </Button>
            </div>
            <div className="p-6">
              {Object.entries(groupBy(KEY_OPTIONS, (o) => o.group)).map(([group, opts]) => (
                <div key={group} className="mb-6 last:mb-0">
                  <div className="text-2xs tracking-widest uppercase text-text-muted mb-3">
                    {group}
                  </div>
                  <div className="grid grid-cols-3 sm:grid-cols-5 md:grid-cols-8 gap-1.5">
                    {opts.map((opt) => (
                      <button
                        key={opt.label}
                        onClick={() => handleKeyPick(opt)}
                        className="h-10 px-2 border border-ink-400 text-2xs tracking-widest uppercase text-text-secondary hover:border-phosphor hover:text-phosphor hover:bg-phosphor/5 transition-colors"
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function LayerToggle({ layer, onChange }: { layer: 0 | 1; onChange: (l: 0 | 1) => void }) {
  return (
    <div className="inline-flex border border-ink-400">
      {([0, 1] as const).map((l) => (
        <button
          key={l}
          onClick={() => onChange(l)}
          className={cn(
            'h-10 px-4 text-2xs tracking-widest uppercase border-r border-ink-400 last:border-r-0',
            layer === l ? 'text-phosphor bg-phosphor/10' : 'text-text-muted hover:text-text-primary'
          )}
        >
          {l === 0 ? 'BASE' : 'FN'}
        </button>
      ))}
    </div>
  );
}

function groupBy<T, K extends string>(items: T[], keyFn: (item: T) => K): Record<K, T[]> {
  const out = {} as Record<K, T[]>;
  for (const item of items) {
    const key = keyFn(item);
    if (!out[key]) out[key] = [];
    out[key].push(item);
  }
  return out;
}

function VariantToggle({
  variant,
  onChange,
}: {
  variant: LayoutVariant;
  onChange: (v: LayoutVariant) => void;
}) {
  return (
    <div className="inline-flex border border-ink-400" role="group" aria-label="Physical layout">
      {(['ansi', 'iso'] as const).map((v) => (
        <button
          key={v}
          onClick={() => onChange(v)}
          aria-pressed={variant === v}
          className={cn(
            'h-10 px-4 text-2xs tracking-widest uppercase border-r border-ink-400 last:border-r-0',
            variant === v ? 'text-phosphor bg-phosphor/10' : 'text-text-muted hover:text-text-primary'
          )}
        >
          {v}
        </button>
      ))}
    </div>
  );
}

function KeyDetails({
  k,
  legends,
  base,
  fn,
  onClose,
  change,
}: {
  k: PhysicalKey;
  legends: LegendSet;
  base: KeyBinding | undefined;
  fn: KeyBinding | undefined;
  onClose: () => void;
  change: { disabled: string } | { layerName: string; onClick: () => void };
}) {
  const printed = printedLegend(k, legends);
  const row = (name: string, b: KeyBinding | undefined) => (
    <div className="flex items-baseline justify-between gap-4 py-2 border-b border-ink-600 last:border-b-0">
      <span className="text-2xs tracking-widest uppercase text-text-muted">{name}</span>
      {b === undefined ? (
        <span className="text-xs text-text-faint">Not read yet</span>
      ) : isUnbound(b) ? (
        <span className="text-xs text-text-secondary">
          Empty slot <span className="text-text-faint font-mono">(00 00 00 00)</span>
        </span>
      ) : (
        <span className="text-xs text-text-primary">
          <span className="text-phosphor">{bindingLabel(b, legends)}</span>{' '}
          <span className="text-text-faint font-mono">{bindingRaw(b)}</span>
        </span>
      )}
    </div>
  );
  return (
    <Panel padding="lg">
      <div className="flex items-start justify-between mb-3">
        <div>
          <div className="text-2xs tracking-widest uppercase text-text-muted">
            KEY // SLOT {k.slot.toString().padStart(3, '0')} · PAGE {k.page} · PAGENUMBER {k.pageNumber}
          </div>
          <div className="text-lg text-text-primary mt-1">
            {printed.label}
            {printed.sublabel ? ` ${printed.sublabel}` : ''}
          </div>
        </div>
        <Button variant="ghost" size="sm" onClick={onClose}>
          CLOSE
        </Button>
      </div>
      {row('BASE LAYER', base)}
      {row('FN LAYER', fn)}
      <div className="mt-4 flex items-center gap-3">
        {'onClick' in change ? (
          <Button size="sm" onClick={change.onClick}>
            CHANGE ON {change.layerName} LAYER
          </Button>
        ) : (
          <p className="text-2xs text-text-faint">{change.disabled}</p>
        )}
      </div>
    </Panel>
  );
}

function LegendToggle({
  value,
  onChange,
}: {
  value: LegendSetId;
  onChange: (id: LegendSetId) => void;
}) {
  const options: { id: LegendSetId; label: string }[] = [
    { id: 'us', label: 'US' },
    { id: 'sv', label: 'SV/FI' },
  ];
  return (
    <div className="inline-flex border border-ink-400" role="group" aria-label="Keycap legends">
      {options.map((o) => (
        <button
          key={o.id}
          onClick={() => onChange(o.id)}
          aria-pressed={value === o.id}
          title="Keycap legends for your OS keyboard language. Display only; nothing is written to the keyboard."
          className={cn(
            'h-10 px-4 text-2xs tracking-widest uppercase border-r border-ink-400 last:border-r-0',
            value === o.id ? 'text-phosphor bg-phosphor/10' : 'text-text-muted hover:text-text-primary'
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
