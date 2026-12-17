import { useRef, useState } from 'react';
import { type ND75Device, SCREEN, FRAME_BYTES, rgbaToRgb565 } from '@control-room/protocol';
import { Panel } from '../components/Panel';
import { Button } from '../components/Button';
import { SectionHeader } from '../components/SectionHeader';
import { formatBytes, cn } from '../lib/utils';
import { WIDGETS, type Widget } from '../lib/widgets';
import { useLcdWidget } from '../hooks/useLcdWidget';
import { WidgetSettings } from '../components/WidgetSettings';
import { ThemePicker } from '../components/ThemePicker';
import { findTheme, DEFAULT_THEME_ID } from '../lib/widget-themes';
import { loadConfig, saveConfig } from '../lib/widget-config';

const APPEARANCE_ID = 'appearance';
interface Appearance {
  themeId: string;
  inverted: boolean;
}

interface ScreenViewProps {
  device: ND75Device;
}

interface UploadState {
  status: 'idle' | 'processing' | 'uploading' | 'ok' | 'error';
  message?: string;
  progress?: number;
}

/** Chilkey caps GIFs at 60 frames; extra frames are dropped. */
const MAX_GIF_FRAMES = 60;

/** Cover-fit a drawable onto the 135x240 frame, centered, black letterbox. */
function coverFit(
  ctx: CanvasRenderingContext2D,
  source: CanvasImageSource,
  srcW: number,
  srcH: number
): void {
  const scale = Math.max(SCREEN.width / srcW, SCREEN.height / srcH);
  const dw = srcW * scale;
  const dh = srcH * scale;
  const dx = (SCREEN.width - dw) / 2;
  const dy = (SCREEN.height - dh) / 2;
  ctx.fillStyle = '#000';
  ctx.fillRect(0, 0, SCREEN.width, SCREEN.height);
  ctx.drawImage(source, dx, dy, dw, dh);
}

function frameToRgb565(ctx: CanvasRenderingContext2D): Uint8Array {
  const imageData = ctx.getImageData(0, 0, SCREEN.width, SCREEN.height);
  return rgbaToRgb565(new Uint8Array(imageData.data.buffer));
}

/**
 * Decode an animated GIF into concatenated RGB565 frames + per-frame delays
 * using the browser's WebCodecs ImageDecoder (Chrome-only, same as WebHID).
 * Each frame is cover-fitted to the LCD; delays are clamped to a single byte.
 */
async function decodeAnimatedFrames(
  file: File,
  ctx: CanvasRenderingContext2D,
  onProgress?: (frame: number, total: number) => void
): Promise<{ pixels: Uint8Array; delaysMs: number[] }> {
  const decoder = new ImageDecoder({ data: await file.arrayBuffer(), type: file.type });
  await decoder.tracks.ready;
  await decoder.completed;
  const track = decoder.tracks.selectedTrack;
  const total = Math.min(track?.frameCount ?? 1, MAX_GIF_FRAMES);

  const frames: Uint8Array[] = [];
  const delaysMs: number[] = [];
  for (let i = 0; i < total; i++) {
    const { image } = await decoder.decode({ frameIndex: i });
    coverFit(ctx, image, image.displayWidth, image.displayHeight);
    frames.push(frameToRgb565(ctx));
    const durationUs = image.duration ?? 0;
    delaysMs.push(Math.min(255, Math.max(0, Math.round(durationUs / 1000))));
    image.close();
    onProgress?.(i + 1, total);
  }
  decoder.close();

  const totalBytes = frames.reduce((n, f) => n + f.length, 0);
  const pixels = new Uint8Array(totalBytes);
  let offset = 0;
  for (const f of frames) {
    pixels.set(f, offset);
    offset += f.length;
  }
  return { pixels, delaysMs };
}

type Mode = 'clock' | 'text' | 'weather' | 'picture';

const MODES: { id: Mode; name: string; hint: string }[] = [
  { id: 'clock', name: 'Clock', hint: 'Time and date' },
  { id: 'text', name: 'Text', hint: 'A short message' },
  { id: 'weather', name: 'Weather', hint: 'Where you are' },
  { id: 'picture', name: 'Picture', hint: 'Image or GIF' },
];

interface Picture {
  name: string;
  pixels: Uint8Array;
  delaysMs: number[];
}

export function ScreenView({ device }: ScreenViewProps) {
  const [mode, setMode] = useState<Mode>('clock');
  const [widgetActive, setWidgetActive] = useState(false);
  const [customText, setCustomText] = useState('HELLO');
  const [picture, setPicture] = useState<Picture | null>(null);
  const [upload, setUpload] = useState<UploadState>({ status: 'idle' });
  const [sentAt, setSentAt] = useState<Date | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  const [themeId, setThemeId] = useState<string>(
    () => loadConfig<Appearance>(APPEARANCE_ID)?.themeId ?? DEFAULT_THEME_ID
  );
  const [inverted, setInverted] = useState<boolean>(
    () => loadConfig<Appearance>(APPEARANCE_ID)?.inverted ?? false
  );
  const theme = findTheme(themeId);

  const selectTheme = (id: string) => {
    setThemeId(id);
    saveConfig<Appearance>(APPEARANCE_ID, { themeId: id, inverted });
  };
  const toggleInvert = () => {
    setInverted((prev) => {
      const next = !prev;
      saveConfig<Appearance>(APPEARANCE_ID, { themeId, inverted: next });
      return next;
    });
  };

  const widget: Widget | null =
    mode === 'picture' ? null : (WIDGETS.find((w) => w.id === mode) ?? null);

  if (typeof window !== 'undefined') {
    (window as Window & { __crCustomText?: string }).__crCustomText = customText;
  }

  const {
    canvasRef: widgetPreviewRef,
    state: widgetState,
    renderAndPush,
  } = useLcdWidget({ device, widget, active: widgetActive, theme, inverted });

  const chooseMode = (m: Mode) => {
    setMode(m);
    setWidgetActive(false);
    setSentAt(null);
    setUpload({ status: 'idle' });
  };

  // Decode the chosen file into frames and show it in the preview. Nothing is
  // sent until "Show on keyboard".
  const prepareFile = async (file: File) => {
    setUpload({ status: 'processing', message: 'Reading the picture…' });
    setPicture(null);
    setSentAt(null);
    try {
      const canvas = canvasRef.current!;
      canvas.width = SCREEN.width;
      canvas.height = SCREEN.height;
      const ctx = canvas.getContext('2d')!;
      const animated =
        file.type === 'image/gif' &&
        typeof ImageDecoder !== 'undefined' &&
        (await ImageDecoder.isTypeSupported('image/gif'));

      let pixels: Uint8Array;
      let delaysMs: number[];
      if (animated) {
        const decoded = await decodeAnimatedFrames(file, ctx, (i, total) =>
          setUpload({ status: 'processing', message: `Reading frame ${i} of ${total}…` })
        );
        pixels = decoded.pixels;
        delaysMs = decoded.delaysMs;
      } else {
        const url = URL.createObjectURL(file);
        const img = new Image();
        await new Promise<void>((resolve, reject) => {
          img.onload = () => resolve();
          img.onerror = () => reject(new Error('That file couldn\u2019t be opened as a picture.'));
          img.src = url;
        });
        coverFit(ctx, img, img.naturalWidth || img.width, img.naturalHeight || img.height);
        URL.revokeObjectURL(url);
        pixels = frameToRgb565(ctx);
        delaysMs = [0];
      }
      setPicture({ name: file.name, pixels, delaysMs });
      setUpload({ status: 'idle' });
    } catch (err) {
      setUpload({ status: 'error', message: err instanceof Error ? err.message : 'Unknown error' });
    }
  };

  const sendPicture = async () => {
    if (!picture) return;
    setUpload({ status: 'uploading', message: 'Sending…' });
    try {
      await device.uploadImage(picture.pixels, picture.delaysMs);
      setUpload({ status: 'ok' });
      setSentAt(new Date());
    } catch (err) {
      setUpload({ status: 'error', message: err instanceof Error ? err.message : 'Unknown error' });
    }
  };

  const sendWidget = async () => {
    await renderAndPush();
  };

  const time = (d: Date | number) =>
    new Date(d).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  const every = widget
    ? widget.intervalSec === 60
      ? 'minute'
      : widget.intervalSec > 60
        ? `${widget.intervalSec / 60} minutes`
        : `${widget.intervalSec} seconds`
    : '';

  let status: { text: string; error?: boolean } | null = null;
  if (mode === 'picture') {
    if (upload.status === 'processing' || upload.status === 'uploading')
      status = { text: upload.message ?? 'Working…' };
    else if (upload.status === 'error') status = { text: upload.message ?? 'Failed', error: true };
    else if (sentAt) status = { text: `On the keyboard since ${time(sentAt)}.` };
  } else if (widgetState.status === 'rendering' || widgetState.status === 'uploading') {
    status = { text: 'Sending…' };
  } else if (widgetState.status === 'error') {
    status = { text: widgetState.message, error: true };
  } else if (widgetState.status === 'live') {
    status = {
      text: widgetActive
        ? `On the keyboard, updated every ${every} while this tab is open.`
        : `On the keyboard since ${time(widgetState.lastPushedAt)}.`,
    };
  }

  const busy =
    widgetState.status === 'uploading' ||
    upload.status === 'uploading' ||
    upload.status === 'processing';

  return (
    <div className="mx-auto max-w-6xl px-6 py-8 space-y-6">
      <SectionHeader
        label="Screen"
        subtitle="Choose what the small screen on the keyboard shows."
      />

      <div className="grid gap-10 md:grid-cols-[auto,1fr] border-t border-ink-600 pt-6">
        {/* The keyboard's screen */}
        <figure className="md:sticky md:top-6 self-start">
          <div className="rounded-lg bg-[#1c1b19] p-3 inline-block">
            <div
              className="bg-black overflow-hidden relative"
              style={{ width: SCREEN.width * 1.6, height: SCREEN.height * 1.6 }}
            >
              <canvas
                ref={widgetPreviewRef}
                width={SCREEN.width}
                height={SCREEN.height}
                className={cn('w-full h-full', mode === 'picture' && 'hidden')}
                style={{ imageRendering: 'pixelated' }}
              />
              <canvas
                ref={canvasRef}
                width={SCREEN.width}
                height={SCREEN.height}
                className={cn('w-full h-full', (mode !== 'picture' || !picture) && 'hidden')}
                style={{ imageRendering: 'pixelated' }}
              />
              {mode === 'picture' && !picture && (
                <div className="absolute inset-0 flex items-center justify-center p-6 text-center text-sm text-white/50">
                  {upload.status === 'processing'
                    ? upload.message
                    : 'Choose a picture to see it here'}
                </div>
              )}
            </div>
          </div>
          <figcaption className="mt-2 text-sm text-text-muted max-w-[16rem]">
            Preview. Nothing changes on the keyboard until you press Show on keyboard.
          </figcaption>
        </figure>

        <div className="space-y-8 min-w-0">
          <section>
            <h2 className="font-medium">What to show</h2>
            <div
              className="mt-2 grid grid-cols-2 sm:grid-cols-4 gap-2"
              role="radiogroup"
              aria-label="What to show"
            >
              {MODES.map((m) => (
                <button
                  key={m.id}
                  role="radio"
                  aria-checked={mode === m.id}
                  onClick={() => chooseMode(m.id)}
                  className={cn(
                    'rounded border-2 px-3 py-2.5 text-left',
                    mode === m.id
                      ? 'border-text-primary bg-ink-950'
                      : 'border-ink-600 hover:border-ink-300'
                  )}
                >
                  <div className="font-medium">{m.name}</div>
                  <div className="text-sm text-text-muted">{m.hint}</div>
                </button>
              ))}
            </div>
          </section>

          {mode === 'text' && (
            <section>
              <label className="block max-w-sm">
                <span className="font-medium">Message</span>{' '}
                <span className="text-sm text-text-muted">up to 12 characters</span>
                <input
                  type="text"
                  value={customText}
                  onChange={(e) => setCustomText(e.target.value.slice(0, 12))}
                  className="mt-1 w-full h-10 rounded border border-ink-500 bg-white/60 px-3 outline-none focus:border-text-primary"
                  maxLength={12}
                />
              </label>
            </section>
          )}

          {mode === 'weather' && <WidgetSettings />}

          {mode === 'picture' ? (
            <section>
              <h2 className="font-medium">Picture</h2>
              <p className="text-sm text-text-secondary mt-1 max-w-lg">
                Any image is cropped to fill the screen. Animated GIFs play on the keyboard (the
                first {MAX_GIF_FRAMES} frames).
              </p>
              <input
                type="file"
                ref={fileInput}
                accept="image/*"
                onChange={(e) => {
                  const file = e.target.files?.[0];
                  if (file) prepareFile(file);
                  e.target.value = '';
                }}
                className="hidden"
              />
              <div className="mt-3 flex flex-wrap items-center gap-3">
                <Button
                  variant="secondary"
                  onClick={() => fileInput.current?.click()}
                  disabled={busy}
                >
                  {picture ? 'Choose another…' : 'Choose a picture…'}
                </Button>
                {picture && (
                  <span className="text-sm text-text-secondary">
                    {picture.name}
                    {picture.delaysMs.length > 1 ? `, ${picture.delaysMs.length} frames` : ''} (
                    {formatBytes(picture.pixels.length)})
                  </span>
                )}
              </div>
            </section>
          ) : (
            <ThemePicker
              value={themeId}
              inverted={inverted}
              onSelect={selectTheme}
              onToggleInvert={toggleInvert}
            />
          )}

          <section className="border-t border-ink-600 pt-5">
            <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
              <Button
                size="lg"
                onClick={mode === 'picture' ? sendPicture : sendWidget}
                loading={busy}
                disabled={mode === 'picture' ? !picture : !widget}
              >
                Show on keyboard
              </Button>
              {widget && widget.intervalSec > 0 && (
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    className="accent-text-primary"
                    checked={widgetActive}
                    onChange={() => setWidgetActive((a) => !a)}
                  />
                  Keep it up to date
                </label>
              )}
            </div>
            {widget && widget.intervalSec > 0 && (
              <p className="mt-2 text-sm text-text-muted max-w-lg">
                The keyboard can&rsquo;t update the {mode} by itself. With this ticked, this tab
                sends a new one every {every}, as long as it stays open.
              </p>
            )}
            {status && (
              <p className={cn('mt-3 text-sm', status.error ? 'text-danger' : 'text-text-primary')}>
                {status.text}
              </p>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
