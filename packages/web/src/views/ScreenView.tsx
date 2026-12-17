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

export function ScreenView({ device }: ScreenViewProps) {
  const [preview, setPreview] = useState<string | null>(null);
  const [upload, setUpload] = useState<UploadState>({ status: 'idle' });
  const fileInput = useRef<HTMLInputElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  const [widgetId, setWidgetId] = useState<string | null>('clock');
  const [widgetActive, setWidgetActive] = useState(false);
  const [customText, setCustomText] = useState('HELLO');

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

  const widget: Widget | null = widgetId ? (WIDGETS.find((w) => w.id === widgetId) ?? null) : null;

  if (typeof window !== 'undefined') {
    (window as Window & { __crCustomText?: string }).__crCustomText = customText;
  }

  const {
    canvasRef: widgetPreviewRef,
    state: widgetState,
    renderAndPush,
  } = useLcdWidget({
    device,
    widget,
    active: widgetActive,
    theme,
    inverted,
  });

  const handleFile = async (file: File) => {
    setUpload({ status: 'processing' });
    try {
      const url = URL.createObjectURL(file);
      setPreview(url);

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
          setUpload({ status: 'processing', message: `Decoding frame ${i}/${total}` })
        );
        pixels = decoded.pixels;
        delaysMs = decoded.delaysMs;
      } else {
        const img = new Image();
        await new Promise<void>((resolve, reject) => {
          img.onload = () => resolve();
          img.onerror = () => reject(new Error('Failed to load image'));
          img.src = url;
        });
        coverFit(ctx, img, img.naturalWidth || img.width, img.naturalHeight || img.height);
        pixels = frameToRgb565(ctx);
        delaysMs = [0];
      }

      setUpload({ status: 'uploading' });
      const start = performance.now();
      await device.uploadImage(pixels, delaysMs);
      const elapsed = Math.round(performance.now() - start);

      const frameNote = delaysMs.length > 1 ? `${delaysMs.length} frames · ` : '';
      setUpload({
        status: 'ok',
        message: `Uploaded ${frameNote}${formatBytes(pixels.length)} in ${elapsed}ms`,
      });
    } catch (err) {
      setUpload({
        status: 'error',
        message: err instanceof Error ? err.message : 'Unknown error',
      });
    }
  };

  const busy = widgetState.status === 'uploading' || widgetState.status === 'rendering';
  const widgetStatus =
    widgetState.status === 'rendering'
      ? 'Drawing…'
      : widgetState.status === 'uploading'
        ? 'Sending…'
        : widgetState.status === 'live'
          ? widgetActive
            ? widgetState.nextPushAt
              ? `Updating; next in ${Math.max(0, Math.round((widgetState.nextPushAt - Date.now()) / 1000))} s`
              : 'Updating'
            : 'Sent'
          : '';

  return (
    <div className="mx-auto max-w-6xl px-6 py-8 space-y-6">
      <SectionHeader
        label="Screen"
        subtitle={`The ${SCREEN.width}×${SCREEN.height} screen above the arrow keys. Show a clock, text or the weather, or a picture.`}
      />

      <Panel>
        <div className="grid gap-8 md:grid-cols-[1fr,auto]">
          <div className="space-y-5 min-w-0">
            <fieldset>
              <legend className="font-medium mb-2">Show</legend>
              <div className="space-y-1.5">
                {WIDGETS.map((w) => (
                  <WidgetRow
                    key={w.id}
                    widget={w}
                    active={w.id === widgetId}
                    onSelect={() => setWidgetId(w.id)}
                  />
                ))}
              </div>
            </fieldset>

            {widgetId === 'text' && (
              <label className="block text-sm max-w-xs">
                <span className="font-medium">Text</span>{' '}
                <span className="text-text-muted">up to 12 characters</span>
                <input
                  type="text"
                  value={customText}
                  onChange={(e) => setCustomText(e.target.value.slice(0, 12))}
                  className="mt-1 w-full h-9 rounded border border-ink-500 bg-ink-950 px-2 text-sm outline-none focus:border-text-primary"
                  maxLength={12}
                />
              </label>
            )}

            {widget && (
              <ThemePicker
                value={themeId}
                inverted={inverted}
                onSelect={selectTheme}
                onToggleInvert={toggleInvert}
              />
            )}

            <div className="flex flex-wrap items-center gap-4">
              <Button
                onClick={renderAndPush}
                disabled={!widget || widgetState.status === 'uploading'}
              >
                Send to screen
              </Button>
              {widget && widget.intervalSec > 0 && (
                <label className="flex items-center gap-2 text-sm cursor-pointer">
                  <input
                    type="checkbox"
                    className="accent-text-primary"
                    checked={widgetActive}
                    onChange={() => setWidgetActive((a) => !a)}
                  />
                  Keep it updated (every{' '}
                  {widget.intervalSec >= 60
                    ? `${widget.intervalSec / 60} min`
                    : `${widget.intervalSec} s`}
                  )
                </label>
              )}
              {widgetStatus && (
                <span className={cn('text-sm', busy ? 'text-text-muted' : 'text-text-secondary')}>
                  {widgetStatus}
                </span>
              )}
            </div>
            {widgetState.status === 'error' && (
              <p className="text-sm text-danger">{widgetState.message}</p>
            )}
          </div>

          <figure className="text-center">
            <div
              className="mx-auto bg-black rounded overflow-hidden"
              style={{ width: 135 * 1.4, height: 240 * 1.4 }}
            >
              <canvas
                ref={widgetPreviewRef}
                width={SCREEN.width}
                height={SCREEN.height}
                className="w-full h-full"
                style={{ imageRendering: 'pixelated' }}
              />
            </div>
            <figcaption className="mt-2 text-sm text-text-muted">Preview</figcaption>
          </figure>
        </div>
      </Panel>

      <Panel>
        <div className="grid gap-8 md:grid-cols-[1fr,auto]">
          <div>
            <h2 className="font-medium">Picture</h2>
            <p className="text-sm text-text-secondary mt-1 max-w-xl">
              Cropped to fill {SCREEN.width}×{SCREEN.height}. GIFs play as animations, up to{' '}
              {MAX_GIF_FRAMES} frames. Each frame is {FRAME_BYTES.toLocaleString()} bytes.
            </p>
            <input
              type="file"
              ref={fileInput}
              accept="image/*"
              onChange={(e) => {
                const file = e.target.files?.[0];
                if (file) handleFile(file);
              }}
              className="hidden"
            />
            <div className="mt-3 flex flex-wrap items-center gap-4">
              <Button variant="secondary" onClick={() => fileInput.current?.click()}>
                Choose a picture…
              </Button>
              {(upload.status === 'processing' || upload.status === 'uploading') && (
                <span className="text-sm text-text-muted">{upload.message ?? 'Sending…'}</span>
              )}
              {upload.message && (upload.status === 'ok' || upload.status === 'error') && (
                <span
                  className={cn(
                    'text-sm',
                    upload.status === 'ok' ? 'text-text-secondary' : 'text-danger'
                  )}
                >
                  {upload.message}
                </span>
              )}
            </div>
          </div>
          <figure className="text-center">
            <div
              className="mx-auto bg-black rounded overflow-hidden relative"
              style={{ width: 135 * 1.4, height: 240 * 1.4 }}
            >
              <canvas
                ref={canvasRef}
                width={SCREEN.width}
                height={SCREEN.height}
                className="w-full h-full"
                style={{ imageRendering: 'pixelated' }}
              />
              {!preview && (
                <div className="absolute inset-0 flex items-center justify-center text-sm text-white/40">
                  No picture
                </div>
              )}
            </div>
            <figcaption className="mt-2 text-sm text-text-muted">Preview</figcaption>
          </figure>
        </div>
      </Panel>

      <WidgetSettings />
    </div>
  );
}

interface WidgetRowProps {
  widget: Widget;
  active: boolean;
  onSelect: () => void;
}

function WidgetRow({ widget, active, onSelect }: WidgetRowProps) {
  return (
    <label className="flex items-start gap-2 text-sm cursor-pointer">
      <input
        type="radio"
        name="widget"
        className="mt-1 accent-text-primary"
        checked={active}
        onChange={onSelect}
      />
      <span>
        {widget.name} <span className="text-text-muted">{widget.description}</span>
      </span>
    </label>
  );
}
