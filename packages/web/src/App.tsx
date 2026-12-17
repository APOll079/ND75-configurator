import { useState } from 'react';
import { useDevice } from './hooks/useDevice';
import { ConnectView } from './views/ConnectView';
import { AppHeader, type Tab } from './components/AppHeader';
import { KeymapView } from './views/KeymapView';
import { LightingView } from './views/LightingView';
import { QuickActionsView } from './views/QuickActionsView';
import { ScreenView } from './views/ScreenView';
import { SettingsView } from './views/SettingsView';

export function App() {
  const { status, device, connect, disconnect } = useDevice();
  const [tab, setTab] = useState<Tab>('keymap');

  if (status.state === 'initializing') {
    return (
      <div className="min-h-screen flex items-center justify-center bg-ink-950">
        <div className="flex items-center gap-3 text-text-muted">
          <span className="text-sm">Looking for your keyboard…</span>
        </div>
      </div>
    );
  }

  if (status.state !== 'connected' || !device) {
    return <ConnectView status={status} onConnect={connect} />;
  }

  return (
    <div className="min-h-screen flex flex-col bg-ink-950">
      <AppHeader
        status={status}
        activeTab={tab}
        onTabChange={setTab}
        onDisconnect={disconnect}
      />
      <main className="flex-1 pb-16">
        {tab === 'keymap' && <KeymapView device={device} />}
        {tab === 'lighting' && <LightingView device={device} />}
        {tab === 'actions' && <QuickActionsView device={device} />}
        {tab === 'screen' && <ScreenView device={device} />}
        {tab === 'settings' && <SettingsView device={device} />}
      </main>
    </div>
  );
}
