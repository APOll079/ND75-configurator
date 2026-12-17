import { useMemo, useState } from 'react';
import {
  type ND75Device,
  CONSUMER,
  LAYER,
  consumer,
  type KeyBinding,
} from '@control-room/protocol';
import { Panel } from '../components/Panel';
import { Button } from '../components/Button';
import { SectionHeader } from '../components/SectionHeader';
import { ND75_LAYOUT } from '../lib/nd75-layout';
import { defaultBaseKeymap, keymapWithOverrides } from '../lib/preset-keymap';
import { cn } from '../lib/utils';
import { useLayoutVariant } from '../lib/layout-variant';

const ISO_WRITE_BLOCKED =
  'Off for the ISO layout: this writes a whole ANSI base layer, which would clear the ISO key ' +
  'next to Enter (slot 6.11) and any other changes. Use the Keymap tab instead; it changes one key at a time.';

interface QuickActionsViewProps {
  device: ND75Device;
}

interface Action {
  id: string;
  label: string;
  description: string;
  binding: KeyBinding;
}

const ACTIONS: Action[] = [
  {
    id: 'vol_up',
    label: 'Volume up',
    description: 'Turn the volume up',
    binding: consumer(CONSUMER.VolumeUp),
  },
  {
    id: 'vol_dn',
    label: 'Volume down',
    description: 'Turn the volume down',
    binding: consumer(CONSUMER.VolumeDown),
  },
  { id: 'mute', label: 'Mute', description: 'Mute or unmute', binding: consumer(CONSUMER.Mute) },
  {
    id: 'play',
    label: 'Play/pause',
    description: 'Play or pause media',
    binding: consumer(CONSUMER.PlayPause),
  },
  {
    id: 'next',
    label: 'Next track',
    description: 'Skip to the next track',
    binding: consumer(CONSUMER.NextTrack),
  },
  {
    id: 'prev',
    label: 'Previous track',
    description: 'Go to the previous track',
    binding: consumer(CONSUMER.PreviousTrack),
  },
  {
    id: 'calc',
    label: 'Calculator',
    description: 'Open the calculator',
    binding: consumer(CONSUMER.Calculator),
  },
  {
    id: 'mail',
    label: 'Mail',
    description: 'Open your email app',
    binding: consumer(CONSUMER.Mail),
  },
  {
    id: 'browser',
    label: 'Browser home',
    description: 'Open the browser home page',
    binding: consumer(CONSUMER.BrowserHome),
  },
  {
    id: 'search',
    label: 'Search',
    description: 'Open system search',
    binding: consumer(CONSUMER.Search),
  },
];

// Keys that are reasonable rebind targets — not the ones the user types every minute.
const TARGET_KEYS = ['INS', 'DEL', 'PGUP', 'PGDN', 'F9', 'F10', 'F11', 'F12'];

interface PushState {
  status: 'idle' | 'pushing' | 'ok' | 'error';
  message?: string;
}

export function QuickActionsView({ device }: QuickActionsViewProps) {
  const [assignments, setAssignments] = useState<Record<string, string>>({});
  const [push, setPush] = useState<PushState>({ status: 'idle' });
  const { variant } = useLayoutVariant();
  const writesBlocked = variant === 'iso';

  const targets = useMemo(() => ND75_LAYOUT.filter((k) => TARGET_KEYS.includes(k.label)), []);

  // Inverse map: which action is bound to each target slot (for conflict detection).
  const slotInUse = useMemo(() => {
    const m = new Map<number, string>();
    for (const [actionId, slotStr] of Object.entries(assignments)) {
      if (!slotStr) continue;
      const slot = Number(slotStr);
      m.set(slot, actionId);
    }
    return m;
  }, [assignments]);

  const setAction = (actionId: string, slotStr: string) => {
    setAssignments((prev) => {
      const next = { ...prev };
      if (!slotStr) {
        delete next[actionId];
      } else {
        // Remove this slot from any other action.
        for (const id of Object.keys(next)) {
          if (next[id] === slotStr && id !== actionId) delete next[id];
        }
        next[actionId] = slotStr;
      }
      return next;
    });
  };

  const apply = async () => {
    if (writesBlocked) return;
    const overrides = new Map<number, KeyBinding>();
    for (const [actionId, slotStr] of Object.entries(assignments)) {
      if (!slotStr) continue;
      const action = ACTIONS.find((a) => a.id === actionId);
      if (!action) continue;
      overrides.set(Number(slotStr), action.binding);
    }
    if (overrides.size === 0) {
      setPush({ status: 'error', message: 'Pick a key for at least one action first.' });
      return;
    }
    setPush({ status: 'pushing' });
    try {
      await device.writeKeymap(LAYER.BASE, keymapWithOverrides(overrides));
      setPush({
        status: 'ok',
        message: `Applied ${overrides.size} shortcut${overrides.size === 1 ? '' : 's'}.`,
      });
    } catch (err) {
      setPush({
        status: 'error',
        message: err instanceof Error ? err.message : 'Unknown error',
      });
    }
  };

  const restore = async () => {
    if (writesBlocked) return;
    setPush({ status: 'pushing' });
    try {
      await device.writeKeymap(LAYER.BASE, defaultBaseKeymap());
      setAssignments({});
      setPush({ status: 'ok', message: 'Base layer reset to the ND75 defaults.' });
    } catch (err) {
      setPush({
        status: 'error',
        message: err instanceof Error ? err.message : 'Unknown error',
      });
    }
  };

  return (
    <div className="mx-auto max-w-6xl px-6 py-8 space-y-6">
      <SectionHeader
        label="Actions"
        subtitle="Put media and app shortcuts on keys you rarely use. Applying writes a whole base layer."
        action={
          <>
            {push.status === 'pushing' && <span className="text-sm text-text-muted">Writing…</span>}
            {push.message && (
              <span
                className={cn('text-sm', push.status === 'ok' ? 'text-text-muted' : 'text-danger')}
              >
                {push.message}
              </span>
            )}
            <Button
              onClick={apply}
              loading={push.status === 'pushing'}
              disabled={writesBlocked}
              title={writesBlocked ? ISO_WRITE_BLOCKED : undefined}
            >
              Apply
            </Button>
          </>
        }
      />

      {writesBlocked && (
        <p className="text-sm text-text-secondary max-w-3xl border-l-2 border-ink-300 pl-3">
          {ISO_WRITE_BLOCKED}
        </p>
      )}

      <Panel>
        <h2 className="font-medium mb-3">Shortcuts</h2>
        <table className="w-full max-w-3xl text-sm">
          <tbody>
            {ACTIONS.map((action) => {
              const value = assignments[action.id] ?? '';
              return (
                <tr key={action.id} className="border-b border-ink-600 last:border-b-0">
                  <td className="py-2 pr-4">
                    {action.label}
                  </td>
                  <td className="py-2 text-right">
                    <select
                      value={value}
                      onChange={(e) => setAction(action.id, e.target.value)}
                      disabled={writesBlocked}
                      className="h-8 rounded border border-ink-500 bg-ink-950 px-2 text-sm disabled:opacity-50"
                      aria-label={`Key for ${action.label}`}
                    >
                      <option value="">No key</option>
                      {targets.map((t) => {
                        const otherActionId = slotInUse.get(t.slot);
                        const otherAction =
                          otherActionId && otherActionId !== action.id
                            ? ACTIONS.find((a) => a.id === otherActionId)
                            : null;
                        return (
                          <option key={t.slot} value={String(t.slot)}>
                            {t.label}
                            {otherAction ? ` (used by ${otherAction.label})` : ''}
                          </option>
                        );
                      })}
                    </select>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </Panel>

      <Panel>
        <div className="flex flex-wrap items-start justify-between gap-4 max-w-3xl">
          <div>
            <h2 className="font-medium">Reset the base layer</h2>
            <p className="text-sm text-text-secondary mt-1 max-w-xl">
              Writes the stock ND75 base layer back to the keyboard. The Fn layer isn't touched.
            </p>
          </div>
          <Button
            variant="danger"
            onClick={restore}
            disabled={writesBlocked}
            title={writesBlocked ? ISO_WRITE_BLOCKED : undefined}
          >
            Reset to defaults
          </Button>
        </div>
      </Panel>

      <Panel>
        <h2 className="font-medium">Connection mode</h2>
        <p className="text-sm text-text-secondary mt-1 max-w-2xl">
          This is set on the keyboard, not here. The keyboard starts in whatever mode it was last
          in.
        </p>
        <dl className="mt-3 grid grid-cols-[8rem,9rem,1fr] gap-y-1 text-sm max-w-2xl">
          <ModeRef label="USB cable" combo="Fn + T" note="Needed for this app" />
          <ModeRef label="Bluetooth" combo="Fn + Q / W / E" note="Devices 1–3; hold 3 s to pair" />
          <ModeRef label="2.4 GHz dongle" combo="Fn + R" note="Hold 3 s to pair" />
        </dl>
        <p className="text-sm text-text-muted mt-3">From the ND75 manual.</p>
      </Panel>
    </div>
  );
}

function ModeRef({ label, combo, note }: { label: string; combo: string; note: string }) {
  return (
    <>
      <dt>{label}</dt>
      <dd className="font-mono">{combo}</dd>
      <dd className="text-text-muted">{note}</dd>
    </>
  );
}
