import { useState } from 'react';
import {
  type ND75Device,
  timeSyncPayload,
  timeSyncPayloadBCD,
  systemModePayload,
  sleepTimerPayload,
  winLockPayload,
  languagePayload,
  SystemMode,
  Language,
} from '@control-room/protocol';
import { Panel } from '../components/Panel';
import { Button } from '../components/Button';
import { SectionHeader } from '../components/SectionHeader';
import { Segmented } from '../components/Segmented';
import { useLayoutVariant } from '../lib/layout-variant';
import { useLegendSet } from '../lib/legends';
import { cn } from '../lib/utils';

interface SettingsViewProps {
  device: ND75Device;
}

interface ActionState {
  status: 'idle' | 'pending' | 'ok' | 'error';
  message?: string;
}

export function SettingsView({ device }: SettingsViewProps) {
  const [timeAction, setTimeAction] = useState<ActionState>({ status: 'idle' });
  const [encoding, setEncoding] = useState<'byte' | 'bcd'>('byte');
  const [sysMode, setSysMode] = useState<SystemMode>(SystemMode.Mac);
  const [sleepL1, setSleepL1] = useState(5);
  const [sleepL2, setSleepL2] = useState(30);
  const [winLock, setWinLock] = useState(false);
  const [language, setLanguage] = useState<Language>(Language.English);
  const [langAction, setLangAction] = useState<ActionState>({ status: 'idle' });
  const { variant, setVariant } = useLayoutVariant();
  const { legends, setLegends } = useLegendSet();

  const syncTime = async () => {
    setTimeAction({ status: 'pending' });
    try {
      const payload = encoding === 'byte' ? timeSyncPayload() : timeSyncPayloadBCD();
      await device.writeConfig(payload);
      setTimeAction({
        status: 'ok',
        message: `Sent at ${new Date().toLocaleTimeString()} (${encoding === 'byte' ? 'byte' : 'BCD'} encoding). Check the clock on the keyboard.`,
      });
    } catch (err) {
      setTimeAction({
        status: 'error',
        message: err instanceof Error ? err.message : 'unknown error',
      });
    }
  };

  const applySystemMode = async () => {
    try {
      await device.writeConfig(systemModePayload(sysMode));
    } catch (err) {
      console.error(err);
    }
  };

  const applySleepTimer = async () => {
    try {
      await device.writeConfig(sleepTimerPayload(sleepL1, sleepL2));
    } catch (err) {
      console.error(err);
    }
  };

  const applyWinLock = async (locked: boolean) => {
    setWinLock(locked);
    try {
      await device.writeConfig(winLockPayload(locked));
    } catch (err) {
      console.error(err);
    }
  };

  const applyLanguage = async (lang: Language) => {
    setLanguage(lang);
    setLangAction({ status: 'pending' });
    try {
      await device.writeConfig(languagePayload(lang));
      setLangAction({
        status: 'ok',
        message: 'Sent. Check the keyboard\u2019s screen.',
      });
    } catch (err) {
      setLangAction({
        status: 'error',
        message: err instanceof Error ? err.message : 'unknown error',
      });
    }
  };

  return (
    <div className="mx-auto max-w-6xl px-6 py-8 space-y-6">
      <SectionHeader
        label="Settings"
        subtitle="The keyboard settings below are stored on the keyboard."
      />

      <Row
        title="Clock"
        body={
          <>
            Sets the clock on the keyboard's screen to your computer's time. The format the keyboard
            expects isn't documented and this hasn't been confirmed to work; if the clock doesn't
            change, try the other encoding.
          </>
        }
      >
        <Segmented
          label="Encoding"
          value={encoding}
          options={[
            { value: 'byte', label: 'Byte' },
            { value: 'bcd', label: 'BCD' },
          ]}
          onChange={setEncoding}
        />
        <Button size="sm" onClick={syncTime} loading={timeAction.status === 'pending'}>
          Set the clock
        </Button>
        {timeAction.message && <Note ok={timeAction.status === 'ok'}>{timeAction.message}</Note>}
      </Row>

      <Row title="Operating system" body="Same as Fn+A (Windows) and Fn+S (Mac) on the keyboard.">
        <Segmented
          value={sysMode}
          options={[
            { value: SystemMode.Windows, label: 'Windows' },
            { value: SystemMode.Mac, label: 'Mac' },
          ]}
          onChange={setSysMode}
        />
        <Button size="sm" variant="secondary" onClick={applySystemMode}>
          Apply
        </Button>
      </Row>

      <Row
        title="Sleep"
        body="After the first time the backlight turns off. After the second, Bluetooth disconnects and the keyboard goes into deep standby. Defaults: 5 and 30 minutes."
      >
        <NumberField label="Backlight off after" value={sleepL1} onChange={setSleepL1} max={60} />
        <NumberField label="Standby after" value={sleepL2} onChange={setSleepL2} max={240} />
        <Button size="sm" variant="secondary" onClick={applySleepTimer}>
          Apply
        </Button>
      </Row>

      <Row
        title="Windows key"
        body="Turn the Windows/Cmd key off, e.g. while gaming. Same as Fn+Win."
      >
        <label className="flex items-center gap-2 text-sm cursor-pointer">
          <input
            type="checkbox"
            className="accent-text-primary"
            checked={winLock}
            onChange={(e) => applyWinLock(e.target.checked)}
          />
          Windows key off
        </label>
      </Row>

      <Row
        title="Screen language"
        body="The keyboard's screen text is in Chinese by default. There's no documented way to change it, so this sends a guess; if nothing changes, it didn't work."
      >
        <Segmented
          value={language}
          options={[
            { value: Language.English, label: 'English' },
            { value: Language.Chinese, label: '中文' },
          ]}
          onChange={applyLanguage}
        />
        {langAction.message && <Note ok={langAction.status === 'ok'}>{langAction.message}</Note>}
      </Row>

      <h2 className="pt-6 text-lg font-semibold">This app</h2>
      <Row
        title="Layout"
        body="Which board to draw. ISO has the tall Enter and the extra key left of Z."
      >
        <Segmented
          value={variant}
          options={[
            { value: 'iso', label: 'ISO' },
            { value: 'ansi', label: 'ANSI' },
          ]}
          onChange={setVariant}
        />
      </Row>
      <Row
        title="Key labels"
        body="Which characters to print on the keys. Only changes the drawing; your computer's keyboard layout decides what is typed."
      >
        <Segmented
          value={legends.id}
          options={[
            { value: 'sv', label: 'Swedish/Finnish' },
            { value: 'us', label: 'US' },
          ]}
          onChange={setLegends}
        />
      </Row>
    </div>
  );
}

function Row({
  title,
  body,
  children,
}: {
  title: string;
  body: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <Panel>
      <div className="grid gap-x-10 gap-y-3 md:grid-cols-[18rem,1fr]">
        <div>
          <h2 className="font-medium">{title}</h2>
          <p className="mt-1 text-sm text-text-secondary leading-relaxed">{body}</p>
        </div>
        <div className="flex flex-wrap items-center gap-x-5 gap-y-3 self-start md:pt-0.5">
          {children}
        </div>
      </div>
    </Panel>
  );
}

function Note({ ok, children }: { ok: boolean; children: React.ReactNode }) {
  return (
    <span className={cn('text-sm', ok ? 'text-text-secondary' : 'text-danger')}>{children}</span>
  );
}

function NumberField({
  label,
  value,
  onChange,
  max,
}: {
  label: string;
  value: number;
  onChange: (v: number) => void;
  max: number;
}) {
  return (
    <label className="flex items-center gap-2 text-sm">
      {label}
      <input
        type="number"
        min={0}
        max={max}
        value={value}
        onChange={(e) => onChange(Math.max(0, Math.min(max, Number(e.target.value))))}
        className="h-8 w-16 rounded border border-ink-500 bg-ink-950 px-2 text-right outline-none focus:border-text-primary"
      />
      min
    </label>
  );
}
