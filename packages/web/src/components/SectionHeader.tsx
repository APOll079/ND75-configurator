import { cn } from '../lib/utils';

interface SectionHeaderProps {
  /** Unused; kept so callers don't break. */
  index?: string;
  label: string;
  subtitle?: string;
  className?: string;
  action?: React.ReactNode;
}

export function SectionHeader({ label, subtitle, className, action }: SectionHeaderProps) {
  return (
    <div className={cn('flex flex-wrap items-end justify-between gap-4', className)}>
      <div>
        <h1 className="text-2xl font-semibold text-text-primary">{toSentence(label)}</h1>
        {subtitle && (
          <p className="mt-1 text-sm text-text-secondary max-w-2xl leading-relaxed">{subtitle}</p>
        )}
      </div>
      {action && <div className="shrink-0 flex items-center gap-3">{action}</div>}
    </div>
  );
}

function toSentence(label: string): string {
  const l = label.toLowerCase();
  return l.charAt(0).toUpperCase() + l.slice(1);
}
