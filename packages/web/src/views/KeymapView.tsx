import { useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  type ND75Device,
  LAYER,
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
import { Segmented } from '../components/Segmented';
import { KeyboardLayout } from '../components/KeyboardLayout';
import { ConfirmChange, KeyPicker, downloadBackup, type WriteStatus } from '../components/IsoRemap';
import { type PhysicalKey } from '../lib/nd75-layout';
import { useLayoutVariant } from '../lib/layout-variant';
import { bindingLabel, bindingRaw, isUnbound } from '../lib/binding-label';
import { printedLegend, useLegendSet, type LegendSet } from '../lib/legends';
import { cn } from '../lib/utils';
import { FN_DEFAULTS, FN_LOCKED } from '../lib/fn-defaults';

interface KeymapViewProps {
  device: ND75Device;
}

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
  const { layout } = useLayoutVariant();
  const { legends } = useLegendSet();
  const [read, setRead] = useState<ReadState>({ status: 'idle' });
  const [picking, setPicking] = useState(false);
  const [pending, setPending] = useState<Pending | null>(null);
  const [write, setWrite] = useState<WriteStatus>({ status: 'idle' });
  const [undo, setUndo] = useState<{
    layer: Layer;
    k: PhysicalKey;
    before: Uint8Array[];
  } | null>(null);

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
  const rawOf = (l: Layer) =>
    read.status === 'ok' ? (l === LAYER.BASE ? read.rawBase : read.rawFn) : null;
  const layerName = (l: Layer) => (l === LAYER.BASE ? 'Base' : 'Fn');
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
        throw new Error(
          'The keyboard changed since your last read. Click READ FROM DEVICE, then try again.'
        );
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
      setWrite({
        status: 'error',
        message: err instanceof Error ? err.message : 'Unknown write error',
      });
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

  // Built-in Fn functions, shown where the Fn layer slot is empty (default).
  const fnDefaultLabels = useMemo(() => {
    const out: Record<number, string> = {};
    for (const [slot, fn] of Object.entries(FN_DEFAULTS)) {
      const b = read.status === 'ok' ? read.fn[Number(slot)] : undefined;
      if (!b || isUnbound(b)) out[Number(slot)] = fn.cap;
    }
    return out;
  }, [read]);

  const backup = () => read.status === 'ok' && downloadBackup(read.rawBase, read.rawFn);

  const openKey = async (k: PhysicalKey) => {
    if (write.status === 'busy' || read.status === 'reading') return;
    setSelected(k);
    setPending(null);
    setWrite({ status: 'idle' });
    if (k.slot === FN_SLOT || (layer === LAYER.FN && FN_LOCKED.has(k.slot))) return;
    // A click opens the key menu; the current bytes are needed first.
    if (read.status !== 'ok' && !(await readFromDevice())) return;
    setPicking(true);
  };

  return (
    <div className="mx-auto max-w-6xl px-6 py-8 space-y-6">
      <SectionHeader
        label="Keymap"
        subtitle="Click a key to change what it does. Each change is shown byte by byte before it's written."
        action={
          <>
            <Button
              variant="ghost"
              size="sm"
              onClick={readFromDevice}
              loading={read.status === 'reading'}
            >
              {read.status === 'ok' ? 'Read again' : 'Read from keyboard'}
            </Button>
            {read.status === 'ok' && (
              <Button variant="secondary" size="sm" onClick={backup}>
                Save backup
              </Button>
            )}
          </>
        }
      />

      <div className="flex flex-wrap items-baseline justify-between gap-4">
        <Segmented
          label="Layer"
          value={layer}
          options={[
            { value: LAYER.BASE as 0 | 1, label: 'Base' },
            { value: LAYER.FN as 0 | 1, label: 'Fn' },
          ]}
          onChange={setLayer}
        />
        <span className="text-sm text-text-muted">
          {read.status === 'ok'
            ? `Read from the keyboard at ${read.at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`
            : read.status === 'reading'
              ? 'Reading…'
              : read.status === 'error'
                ? ''
                : 'Not read from the keyboard yet'}
        </span>
      </div>

      <KeyboardLayout
        layout={layout}
        legends={legends}
        selectedSlot={selected?.slot ?? null}
        labelOverrides={deviceLabels}
        defaultLabels={layer === LAYER.FN ? fnDefaultLabels : undefined}
        fnLayerActive={layer === LAYER.FN}
        onKeySelect={openKey}
      />

      {read.status === 'error' && (
        <p className="text-sm text-danger">Couldn't read the keymap: {read.message}</p>
      )}

      {!pending && (write.status === 'ok' || write.status === 'error') && (
        <div className="flex flex-wrap items-baseline gap-4 text-sm">
          <p className={write.status === 'ok' ? 'text-text-primary' : 'text-danger'}>
            {write.message}
          </p>
          {undo && (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                setWrite({ status: 'idle' });
                setPending({ kind: 'undo', ...undo });
              }}
            >
              Undo
            </Button>
          )}
        </div>
      )}

      {selected && !pending && !picking && read.status !== 'reading' && (
        <KeyDetails
          k={selected}
          legends={legends}
          base={read.status === 'ok' ? read.base[selected.slot] : undefined}
          fn={read.status === 'ok' ? read.fn[selected.slot] : undefined}
          onClose={() => setSelected(null)}
          change={
            read.status !== 'ok'
              ? { disabled: 'Read from the keyboard first.' }
              : selected.slot === FN_SLOT
                ? {
                    disabled:
                      'The Fn key can\u2019t be changed here, so you can\u2019t lose the Fn layer.',
                  }
                : layer === LAYER.FN && FN_LOCKED.has(selected.slot)
                  ? {
                      disabled: FN_DEFAULTS[selected.slot]
                        ? `Fn + this key is ${FN_DEFAULTS[selected.slot]!.name}, built into the keyboard. It\u2019s locked on the Fn layer, as in the official configurator, because the app can\u2019t put it back once overwritten. The base layer can still be changed.`
                        : 'Locked on the Fn layer, as in the official configurator. The base layer can still be changed.',
                    }
                  : rawProblems.length > 0
                    ? {
                        disabled: `Changes are off: the layer read looks wrong (${rawProblems.join('; ')}).`,
                      }
                    : {
                        layerName: layerName(layer),
                        onClick: () => setPicking(true),
                      }
          }
        />
      )}

      {layout.fixedKeys.length > 0 && (
        <ul className="space-y-1 text-sm text-text-muted max-w-3xl">
          {layout.fixedKeys.map((f) => (
            <li key={`${f.row}-${f.col}`}>
              The dashed {f.label} {f.sublabel} key isn't in the official configurator's data (left
              Shift is 4.9, Z is 4.10), so it can't be read or changed here. The keyboard sends the
              standard ISO {f.label}
              {f.sublabel} key for it.
            </li>
          ))}
        </ul>
      )}

      {pending &&
        createPortal(
          <div className="fixed inset-0 z-40 bg-text-primary/30 flex items-center justify-center p-4">
            <div className="w-full max-w-xl">
              <ConfirmChange
                title={pending.kind === 'change' ? 'Change this key?' : 'Undo the last change?'}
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
          </div>,
          document.body
        )}

      {picking && selected && (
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
  const row = (name: string, b: KeyBinding | undefined, builtIn?: string) => (
    <>
      <dt className="text-text-muted">{name}</dt>
      <dd>
        {b === undefined ? (
          <span className="text-text-faint">not read</span>
        ) : isUnbound(b) ? (
          <span className="text-text-secondary">
            {builtIn ? `${builtIn} (built in)` : 'default'}{' '}
            <span className="font-mono text-text-faint">00 00 00 00</span>
          </span>
        ) : (
          <>
            {bindingLabel(b, legends)}{' '}
            <span className="font-mono text-text-faint">{bindingRaw(b)}</span>
          </>
        )}
      </dd>
    </>
  );
  return (
    <Panel padding="md">
      <div className="flex items-baseline justify-between gap-4">
        <h2 className="font-medium">
          {printed.label}
          {printed.sublabel ? ` ${printed.sublabel}` : ''}{' '}
          <span className="text-sm font-normal text-text-muted">
            slot {k.slot} (page {k.page}, position {k.pageNumber})
          </span>
        </h2>
        <Button variant="ghost" size="sm" onClick={onClose}>
          Close
        </Button>
      </div>
      <dl className="mt-3 grid grid-cols-[6rem,1fr] gap-y-1 text-sm">
        {row('Base layer', base)}
        {row('Fn layer', fn, FN_DEFAULTS[k.slot]?.name)}
      </dl>
      <div className="mt-4">
        {'onClick' in change ? (
          <Button size="sm" onClick={change.onClick}>
            Change on {change.layerName.toLowerCase()} layer
          </Button>
        ) : (
          <p className="text-sm text-text-muted">{change.disabled}</p>
        )}
      </div>
    </Panel>
  );
}
