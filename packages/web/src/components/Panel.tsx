import { cn } from '../lib/utils';

interface PanelProps {
  children: React.ReactNode;
  className?: string;
  style?: React.CSSProperties;
  /** Vertical space preset. */
  padding?: 'none' | 'sm' | 'md' | 'lg';
  /** Kept for callers; panels are flat sections now. */
  elevation?: 'flat' | 'card' | 'elevated';
}

/** A section of a page: a rule on top, no box or shadow. */
export function Panel({ children, className, style, padding = 'md' }: PanelProps) {
  const paddingClass = { none: '', sm: 'pt-3 pb-1', md: 'pt-5 pb-2', lg: 'pt-6 pb-3' }[padding];
  return (
    <section className={cn('relative border-t border-ink-600', paddingClass, className)} style={style}>
      {children}
    </section>
  );
}
