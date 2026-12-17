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
  const current = WIDGET_THEMES.find((t) => t.id === value);
  return (
    <div>
      <div className="flex flex-wrap items-baseline justify-between gap-3">
        <h3 className="font-medium">
          Colours <span className="font-normal text-text-muted">{current?.name}</span>
        </h3>
        <label className="flex items-center gap-2 text-sm cursor-pointer">
          <input
            type="checkbox"
            className="accent-text-primary"
            checked={inverted}
            onChange={onToggleInvert}
          />
          Invert
        </label>
      </div>
      <div className="mt-2 flex flex-wrap gap-1.5">
        {THEME_GROUPS.flatMap((group) => WIDGET_THEMES.filter((t) => t.group === group)).map(
          (t) => (
            <Swatch
              key={t.id}
              theme={t}
              inverted={inverted}
              selected={t.id === value}
              onClick={() => onSelect(t.id)}
            />
          )
        )}
      </div>
    </div>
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
  return (
    <button
      onClick={onClick}
      aria-pressed={selected}
      aria-label={theme.name}
      title={theme.animate ? `${theme.name} (animated)` : theme.name}
      className={cn(
        'h-9 w-12 rounded flex items-center justify-center border-2',
        selected ? 'border-text-primary' : 'border-transparent hover:border-ink-300'
      )}
      style={{ background: colors.bg }}
    >
      <span
        className={cn('font-mono text-xs font-medium', theme.animate && 'cr-hue')}
        style={{ color: colors.fg }}
      >
        12
      </span>
    </button>
  );
}
