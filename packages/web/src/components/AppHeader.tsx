import type { ConnectionStatus } from '../hooks/useDevice';
import { useLayoutVariant } from '../lib/layout-variant';
import { cn } from '../lib/utils';

export type Tab = 'keymap' | 'lighting' | 'actions' | 'screen' | 'settings';

interface AppHeaderProps {
  status: ConnectionStatus;
  activeTab: Tab;
  onTabChange: (tab: Tab) => void;
  onDisconnect: () => void;
}

const TABS: { id: Tab; label: string }[] = [
  { id: 'keymap', label: 'Keymap' },
  { id: 'lighting', label: 'Lighting' },
  { id: 'actions', label: 'Actions' },
  { id: 'screen', label: 'Screen' },
  { id: 'settings', label: 'Settings' },
];

export function AppHeader({ status, activeTab, onTabChange, onDisconnect }: AppHeaderProps) {
  const firmware = status.state === 'connected' ? status.firmware.version : null;
  const { variant } = useLayoutVariant();

  return (
    <header className="border-b border-ink-600 bg-ink-950">
      <div className="mx-auto max-w-6xl px-6 flex items-stretch gap-10 h-12">
        <div className="flex items-baseline gap-2 self-center">
          <span className="font-semibold">ND75 {variant === 'iso' ? 'ISO' : 'ANSI'}</span>
          {firmware && <span className="text-sm text-text-muted">firmware {firmware.replace(/^v/i, '')}</span>}
        </div>

        <nav className="flex items-stretch gap-6 overflow-x-auto">
          {TABS.map((tab) => {
            const active = tab.id === activeTab;
            return (
              <button
                key={tab.id}
                onClick={() => onTabChange(tab.id)}
                aria-current={active ? 'page' : undefined}
                className={cn(
                  'text-sm border-b-2 -mb-px whitespace-nowrap',
                  active
                    ? 'border-text-primary text-text-primary font-medium'
                    : 'border-transparent text-text-muted hover:text-text-primary'
                )}
              >
                {tab.label}
              </button>
            );
          })}
        </nav>

        <button
          onClick={onDisconnect}
          className="ml-auto self-center text-sm text-text-muted hover:text-text-primary underline-offset-4 hover:underline"
        >
          Disconnect
        </button>
      </div>
    </header>
  );
}
