import { forwardRef } from 'react';
import { cn } from '../lib/utils';

type Variant = 'primary' | 'secondary' | 'ghost' | 'danger';
type Size = 'sm' | 'md' | 'lg';

interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
  loading?: boolean;
  icon?: React.ReactNode;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  (
    {
      variant = 'primary',
      size = 'md',
      loading,
      icon,
      className,
      children,
      disabled,
      ...rest
    },
    ref
  ) => {
    const baseClasses =
      'group relative inline-flex items-center justify-center gap-2 font-medium rounded border transition-colors duration-100 disabled:opacity-40 disabled:cursor-not-allowed';

    const sizeClass = {
      sm: 'h-8 px-3 text-sm',
      md: 'h-9 px-4 text-sm',
      lg: 'h-11 px-5 text-base',
    }[size];

    const variantClass = {
      primary:
        'bg-text-primary text-ink-950 border-text-primary hover:bg-black',
      secondary:
        'bg-transparent text-text-primary border-ink-300 hover:border-text-primary',
      ghost:
        'bg-transparent text-text-secondary border-transparent hover:text-text-primary underline-offset-4 hover:underline',
      danger:
        'bg-transparent text-danger border-danger/40 hover:border-danger',
    }[variant];

    return (
      <button
        ref={ref}
        className={cn(baseClasses, sizeClass, variantClass, className)}
        disabled={disabled || loading}
        {...rest}
      >
        {loading && (
          <span className="absolute inset-0 flex items-center justify-center">
            <span className="block w-3.5 h-3.5 border-2 border-current border-t-transparent rounded-full animate-spin" />
          </span>
        )}
        <span className={cn('flex items-center gap-2', loading && 'opacity-0')}>
          {icon}
          {children}
        </span>
      </button>
    );
  }
);
Button.displayName = 'Button';
