/**
 * Color theme picker for the canvas widgets. Shows a grid of curated swatches
 * (no color wheel by design) grouped by family, plus an Invert toggle that
 * flips background and ink. Each swatch is a tiny faux-LCD preview rendered in
 * that theme's colors; animated themes cycle their ink in the swatch.
 */

import { cn } from '../lib/utils';
import { WIDGET_THEMES, THEME_GROUPS, invertTheme, type WidgetTheme } from '../lib/widget-themes';

interface ThemePickerProps {
  value: string;
  inverted: boolean;
  onSelect: (id: string) => void;
  onToggleInvert: () => void;
}

export function ThemePicker({ value, inverted, onSelect, onToggleInvert }: ThemePickerProps) {
  return (
    <section>
      <div className="flex flex-wrap items-baseline justify-between gap-3">
        <h2 className="font-medium">Colours</h2>
        <label className="flex items-center gap-2 text-sm cursor-pointer">
          <input
            type="checkbox"
            className="accent-text-primary"
            checked={inverted}
            onChange={onToggleInvert}
          />
          Invert (swap background and text)
        </label>
      </div>

      <div className="mt-3 space-y-4">
        {THEME_GROUPS.map((group) => {
          const themes = WIDGET_THEMES.filter((t) => t.group === group);
          if (themes.length === 0) return null;
          return (
            <div key={group}>
              <div className="text-sm text-text-muted mb-1.5">{group}</div>
              <div className="grid grid-cols-3 sm:grid-cols-4 gap-2.5">
                {themes.map((t) => (
                  <Swatch
                    key={t.id}
                    theme={t}
                    inverted={inverted}
                    selected={t.id === value}
                    onClick={() => onSelect(t.id)}
                  />
                ))}
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

interface SwatchProps {
  theme: WidgetTheme;
  inverted: boolean;
  selected: boolean;
  onClick: () => void;
}

function Swatch({ theme, inverted, selected, onClick }: SwatchProps) {
  const colors = inverted ? invertTheme(theme).colors : theme.colors;
  const animated = Boolean(theme.animate);
  return (
    <button
      onClick={onClick}
      aria-pressed={selected}
      title={theme.name}
      className={cn(
        'group rounded-md border p-1.5 text-left transition-all',
        selected
          ? 'border-phosphor ring-2 ring-phosphor/30 shadow-card'
          : 'border-ink-500 hover:border-ink-300'
      )}
    >
      <div
        className="h-14 rounded flex flex-col items-center justify-center gap-1 overflow-hidden"
        style={{ background: colors.bg }}
      >
        <span
          className={cn('font-mono text-sm font-bold leading-none', animated && 'cr-hue')}
          style={{ color: colors.fg }}
        >
          12:34
        </span>
        <span className="block h-[3px] w-7 rounded-full" style={{ background: colors.accent }} />
      </div>
      <div className="mt-1.5 flex items-center gap-1">
        <span className="text-2xs font-medium text-text-secondary truncate">{theme.name}</span>
        {animated && <span className="text-2xs text-phosphor-dim shrink-0">●</span>}
      </div>
    </button>
  );
}
