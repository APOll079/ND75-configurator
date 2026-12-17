import { cn } from '../lib/utils';

/** A small choice of 2-3 options, shown as text with the active one underlined. */
export function Segmented<T extends string | number>({
  label,
  value,
  options,
  onChange,
  title,
}: {
  label?: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  title?: string;
}) {
  return (
    <div className="inline-flex items-baseline gap-3 text-sm" role="group" aria-label={label} title={title}>
      {label && <span className="text-text-muted">{label}</span>}
      {options.map((o) => (
        <button
          key={String(o.value)}
          onClick={() => onChange(o.value)}
          aria-pressed={value === o.value}
          className={cn(
            'underline-offset-[6px] decoration-2',
            value === o.value
              ? 'text-text-primary font-medium underline'
              : 'text-text-muted hover:text-text-primary'
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
