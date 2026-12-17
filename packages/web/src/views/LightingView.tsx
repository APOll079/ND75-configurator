import { useState } from 'react';
import {
  type ND75Device,
  LightingMode,
  LIGHTING_MODE_NAMES,
  DEFAULT_RGB_STATE,
  type RGBState,
} from '@control-room/protocol';
import { Segmented } from '../components/Segmented';
import { Button } from '../components/Button';
import { SectionHeader } from '../components/SectionHeader';
import { KeyboardLayout } from '../components/KeyboardLayout';
import { useLayoutVariant } from '../lib/layout-variant';
import { useLegendSet } from '../lib/legends';
import { cn, rgbToHex, hexToRgb } from '../lib/utils';

interface LightingViewProps {
  device: ND75Device;
}

export function LightingView({ device }: LightingViewProps) {
  const [state, setState] = useState<RGBState>(DEFAULT_RGB_STATE);
  const { layout } = useLayoutVariant();
  const { legends } = useLegendSet();
  const [pushing, setPushing] = useState(false);
  const [lastPush, setLastPush] = useState<{ ok: boolean; message: string } | null>(null);

  const update = (changes: Partial<RGBState>) => {
    setState((prev) => ({ ...prev, ...changes }));
  };

  const push = async () => {
    setPushing(true);
    setLastPush(null);
    const start = performance.now();
    try {
      await device.setRGBState(state);
      const elapsed = Math.round(performance.now() - start);
      setLastPush({ ok: true, message: `Sent (${elapsed} ms)` });
    } catch (err) {
      setLastPush({
        ok: false,
        message: err instanceof Error ? err.message : 'Unknown error',
      });
    } finally {
      setPushing(false);
    }
  };

  const hex = rgbToHex(state.color);

  return (
    <div className="mx-auto max-w-6xl px-6 py-8 space-y-6">
      <SectionHeader
        label="Lighting"
        subtitle="Choose an effect and colour, then send it. The keyboard keeps it after a restart."
        action={
          <>
            {lastPush && (
              <span className={cn('text-sm', lastPush.ok ? 'text-text-muted' : 'text-danger')}>
                {lastPush.message}
              </span>
            )}
            <Button onClick={push} loading={pushing}>
              Send to keyboard
            </Button>
          </>
        }
      />

      <KeyboardLayout
        layout={layout}
        legends={legends}
        keyColors={
          state.mode === LightingMode.Off
            ? {}
            : Object.fromEntries(layout.keys.map((k) => [k.slot, hex]))
        }
      />
      <p className="text-sm text-text-muted">
        The preview shows the colour only; the effect itself runs on the keyboard.
      </p>

      <div className="grid gap-x-10 gap-y-8 border-t border-ink-600 pt-6 md:grid-cols-[1fr,16rem,16rem]">
        <fieldset>
          <legend className="font-medium mb-2">Effect</legend>
          <div className="grid grid-cols-2 sm:grid-cols-3 gap-x-4 gap-y-1">
            {LIGHTING_MODE_NAMES.map((name, idx) => (
              <label key={idx} className="flex items-center gap-2 text-sm cursor-pointer py-0.5">
                <input
                  type="radio"
                  name="effect"
                  className="accent-text-primary"
                  checked={state.mode === idx}
                  onChange={() => update({ mode: idx as LightingMode })}
                />
                {name}
              </label>
            ))}
          </div>
        </fieldset>

        <div>
          <h2 className="font-medium mb-2">Colour</h2>
          <div className="flex items-center gap-3">
            <label className="relative block w-12 h-12 cursor-pointer rounded border border-ink-500 overflow-hidden">
              <span className="absolute inset-0" style={{ background: hex }} />
              <input
                type="color"
                value={hex}
                onChange={(e) => {
                  const rgb = hexToRgb(e.target.value);
                  if (rgb) update({ color: rgb });
                }}
                className="absolute inset-0 opacity-0 cursor-pointer"
                aria-label="Colour"
              />
            </label>
            <div className="text-sm">
              <div className="font-mono">{hex.toUpperCase()}</div>
              <div className="text-text-muted">
                {state.color.r}, {state.color.g}, {state.color.b}
              </div>
            </div>
          </div>
          <label className="mt-3 flex items-center gap-2 text-sm cursor-pointer">
            <input
              type="checkbox"
              checked={state.singleColor}
              onChange={(e) => update({ singleColor: e.target.checked })}
              className="accent-text-primary"
            />
            Single colour
          </label>
        </div>

        <div className="space-y-4">
          <SliderRow
            label="Brightness"
            value={state.brightness}
            max={6}
            onChange={(v) => update({ brightness: v })}
          />
          <SliderRow
            label="Speed"
            value={state.speed}
            max={6}
            onChange={(v) => update({ speed: v })}
          />
          <Segmented
            label="Direction"
            value={state.direction}
            options={[
              { value: 0, label: 'Normal' },
              { value: 1, label: 'Reversed' },
            ]}
            onChange={(v) => update({ direction: v })}
          />
        </div>
      </div>
    </div>
  );
}

function SliderRow({
  label,
  value,
  max,
  onChange,
}: {
  label: string;
  value: number;
  max: number;
  onChange: (v: number) => void;
}) {
  return (
    <label className="block text-sm">
      <span className="flex justify-between">
        <span className="font-medium">{label}</span>
        <span className="text-text-muted">
          {value} of {max}
        </span>
      </span>
      <input
        type="range"
        min={0}
        max={max}
        step={1}
        value={value}
        onChange={(e) => onChange(Number(e.target.value))}
        className="mt-1 w-full accent-text-primary"
      />
    </label>
  );
}
