/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors: {
        // Plain, warm-paper palette. Token names are kept from upstream
        // (`ink`, `phosphor`) so views didn't all need rewriting; `phosphor`
        // is now the one accent, used only for selected / changed things.
        ink: {
          950: '#f3f2ee', // page
          900: '#f3f2ee', // surfaces sit on the page, no cards
          800: '#e9e7e1', // hover / inset
          700: '#e2dfd8',
          600: '#d8d4cb', // rules
          500: '#c4bfb4', // control borders
          400: '#d8d4cb',
          300: '#a9a398',
        },
        phosphor: {
          DEFAULT: '#c2410c',
          dim: '#9a3412',
          bright: '#ea580c',
          glow: 'rgba(194, 65, 12, 0.10)',
          soft: 'rgba(194, 65, 12, 0.07)',
        },
        amber: {
          DEFAULT: '#a16207',
          dim: '#854d0e',
        },
        danger: {
          DEFAULT: '#b91c1c',
          dim: '#991b1b',
        },
        text: {
          primary: '#1c1b19',
          secondary: '#4a4741',
          muted: '#6f6b63',
          faint: '#9b968c',
        },
      },
      fontFamily: {
        sans: ['"IBM Plex Sans"', 'ui-sans-serif', 'system-ui', 'sans-serif'],
        mono: ['"IBM Plex Mono"', 'ui-monospace', 'monospace'],
      },
      fontSize: {
        '2xs': ['0.75rem', { lineHeight: '1rem' }],
      },
      letterSpacing: {
        widest: '0',
      },
      borderRadius: {
        sm: '2px',
        DEFAULT: '3px',
        md: '3px',
        lg: '4px',
        xl: '4px',
        '2xl': '6px',
      },
      boxShadow: {
        card: 'none',
        elevated: '0 12px 32px rgba(28, 27, 25, 0.18)',
        ring: '0 0 0 2px #1c1b19',
      },
      animation: {
        'pulse-soft': 'pulseSoft 2.2s cubic-bezier(0.4, 0, 0.6, 1) infinite',
        boot: 'boot 0.5s cubic-bezier(0.16, 1, 0.3, 1) both',
      },
      keyframes: {
        pulseSoft: {
          '0%, 100%': { opacity: '1' },
          '50%': { opacity: '0.45' },
        },
        boot: {
          '0%': { opacity: '0', transform: 'translateY(6px)' },
          '100%': { opacity: '1', transform: 'translateY(0)' },
        },
      },
    },
  },
  plugins: [],
};
