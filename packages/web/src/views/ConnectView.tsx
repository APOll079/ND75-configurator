import { Button } from '../components/Button';
import type { ConnectionStatus } from '../hooks/useDevice';
import { isWebHIDSupported } from '../adapters/webhid';

interface ConnectViewProps {
  status: ConnectionStatus;
  onConnect: () => void;
}

export function ConnectView({ status, onConnect }: ConnectViewProps) {
  const supported = isWebHIDSupported();
  const connecting = status.state === 'connecting';

  return (
    <div className="min-h-screen bg-ink-950">
      <div className="mx-auto max-w-2xl px-6 py-16">
        <h1 className="text-2xl font-semibold">Connect your ND75</h1>
        <p className="mt-2 text-text-secondary">
          Control Room changes the keymap, lighting and screen of a Chilkey ND75 from the browser.
        </p>

        <ol className="mt-8 space-y-4 list-decimal pl-5 marker:text-text-muted">
          <li>
            <span className="font-medium">Plug it in with a USB-C cable.</span>{' '}
            <span className="text-text-secondary">
              Bluetooth and the 2.4 GHz dongle don't carry the settings channel.
            </span>
          </li>
          <li>
            <span className="font-medium">Press Fn + T</span>{' '}
            <span className="text-text-secondary">
              to switch the keyboard to USB. Its screen shows USB when it's on.
            </span>
          </li>
          <li>
            <span className="font-medium">Click Connect</span>{' '}
            <span className="text-text-secondary">
              and select every ND75 row in the browser's list (Ctrl- or Cmd-click). The keyboard
              shows up once per interface; with only one selected, the screen and key features
              don't work.
            </span>
          </li>
        </ol>

        <div className="mt-8 flex items-center gap-4">
          <Button size="lg" onClick={onConnect} loading={connecting} disabled={!supported}>
            Connect
          </Button>
          {connecting && <span className="text-sm text-text-muted">Waiting for the keyboard…</span>}
        </div>

        {status.state === 'error' && (
          <p className="mt-4 text-sm text-danger">Couldn't connect: {status.message}</p>
        )}

        {!supported && (
          <p className="mt-4 text-sm text-danger">
            This browser doesn't have WebHID. Use a Chromium-based browser (Chrome, Chromium, Edge,
            Brave, Opera). Firefox and Safari don't support it.
          </p>
        )}

        <h2 className="mt-12 font-medium">Not in the list?</h2>
        <ul className="mt-2 space-y-1.5 text-sm text-text-secondary list-disc pl-5 marker:text-text-faint">
          <li>Try another cable; some USB-C cables only charge.</li>
          <li>Check the keyboard's screen says USB. If not, press Fn + T again.</li>
          <li>Plug straight into the computer instead of a hub.</li>
          <li>Close other apps that may hold the keyboard (Chilkey's driver, VIA, QMK Toolbox).</li>
          <li>
            On Linux, the browser needs access to the keyboard's hidraw devices (a udev rule for
            vendor 36b5, product 2ba7).
          </li>
          <li>Unplug it, wait a few seconds, plug it back in and click Connect again.</li>
        </ul>
      </div>
    </div>
  );
}
