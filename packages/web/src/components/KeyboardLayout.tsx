import { useEffect, useState } from 'react';
import { cn } from '../lib/utils';
import {
  ND75_ANSI,
  ISO_ENTER_BOTTOM,
  type KeyboardLayoutDef,
  type PhysicalKey,
} from '../lib/nd75-layout';
import { LEGENDS_US, type Legend, type LegendSet } from '../lib/legends';

interface KeyboardLayoutProps {
  /** Which physical layout to draw. Defaults to ANSI. */
  layout?: KeyboardLayoutDef;
  /** Keycap legends for the OS keyboard language. Defaults to US. */
  legends?: LegendSet;
  /** Currently selected slot index. */
  selectedSlot?: number | null;
  /** Per-slot color overrides (e.g. for the lighting view to preview RGB). */
  keyColors?: Record<number, string>;
  /** Per-slot label overrides (used when keymap is remapped). */
  labelOverrides?: Record<number, string>;
  /** Per-slot built-in functions (e.g. BT1 on the Fn layer), drawn as normal legends. */
  defaultLabels?: Record<number, string> | undefined;
  /** Whether to highlight the FN layer styling. */
  fnLayerActive?: boolean;
  /** Click handler when a key is selected. */
  onKeySelect?: (key: PhysicalKey) => void;
  className?: string;
}

/** Pixels per 0.25u, so 1u = 56px. */
const SCALE = 14;
const UNIT = 4 * SCALE;
/** Space between neighbouring caps. */
const GAP = 4;
/** Case padding around the keys, and margin around the case for its shadow. */
const CASE_PAD = 16;
const MARGIN = 6;
/** Top-surface inset from the cap's skirt: sides, top, bottom (the "dish"). */
const INSET = { x: 4, top: 3, bottom: 7 };
const R_SKIRT = 6;
const R_TOP = 5;

const FONT = "'IBM Plex Sans', ui-sans-serif, system-ui, sans-serif";

type CapKind = 'alpha' | 'mod' | 'accent';

/** Cap colors: [top surface, skirt] per kind, base and FN layer. */
const CAP_COLORS: Record<CapKind, { top: string; skirt: string; fnTop: string; text: string }> = {
  alpha: { top: '#f7f5f0', skirt: '#d6d1c6', fnTop: '#f6e7dc', text: '#1c1b19' },
  mod: { top: '#dedad1', skirt: '#bcb6a9', fnTop: '#ecd6c6', text: '#33312c' },
  accent: { top: '#45433e', skirt: '#2c2b28', fnTop: '#45433e', text: '#f3f2ee' },
};

/**
 * SVG render of the physical ND75 layout: a case with sculpted two-tone caps.
 * Every addressable key is clickable; keys without a slot are drawn faded.
 */
export function KeyboardLayout({
  selectedSlot,
  keyColors,
  labelOverrides,
  defaultLabels,
  fnLayerActive = false,
  onKeySelect,
  className,
  layout = ND75_ANSI,
  legends = LEGENDS_US,
}: KeyboardLayoutProps) {
  const caseW = layout.width * SCALE + CASE_PAD * 2;
  const caseH = layout.height * SCALE + CASE_PAD * 2;
  // Rows below the function row sit lower by the ¼u gap.
  const rowY = (row: number) => row * UNIT + (row > 0 ? layout.fRowGap * SCALE : 0);
  const widthPx = caseW + MARGIN * 2;
  const heightPx = caseH + MARGIN * 2 + 4;

  return (
    <div className={cn('relative w-full', className)}>
      <svg
        viewBox={`0 0 ${widthPx} ${heightPx}`}
        className="w-full h-auto"
        xmlns="http://www.w3.org/2000/svg"
        role="img"
        aria-label={`ND75 ${layout.name} keyboard layout`}
      >
        <defs>
          <linearGradient id="kbCase" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#2f2e2b" />
            <stop offset="100%" stopColor="#232220" />
          </linearGradient>
          <filter id="kbCaseShadow" x="-5%" y="-5%" width="110%" height="120%">
            <feDropShadow dx="0" dy="4" stdDeviation="4" floodColor="#1c1b19" floodOpacity="0.18" />
          </filter>
          <filter id="kbCapShadow" x="-10%" y="-10%" width="120%" height="130%">
            <feDropShadow dx="0" dy="1.5" stdDeviation="1" floodColor="#000" floodOpacity="0.45" />
          </filter>
          <linearGradient id="kbTopSheen" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#fff" stopOpacity="0.35" />
            <stop offset="100%" stopColor="#fff" stopOpacity="0" />
          </linearGradient>
        </defs>

        {/* Case */}
        <rect
          x={MARGIN}
          y={MARGIN}
          width={caseW}
          height={caseH}
          rx={16}
          fill="url(#kbCase)"
          filter="url(#kbCaseShadow)"
        />
        <rect
          x={MARGIN + 1}
          y={MARGIN + 1}
          width={caseW - 2}
          height={caseH - 2}
          rx={15}
          fill="none"
          stroke="#ffffff"
          strokeOpacity={0.06}
        />

        <g transform={`translate(${MARGIN + CASE_PAD}, ${MARGIN + CASE_PAD})`}>
          {layout.keys.map((k) => {
            const isSelected = selectedSlot === k.slot;
            const legend = legendFor(legends, k);
            const override = labelOverrides?.[k.slot];
            const remapped = override !== undefined;
            const builtIn = remapped ? undefined : defaultLabels?.[k.slot];
            const kind = capKind(k);
            const color = keyColors?.[k.slot];
            return (
              <g
                key={k.slot}
                transform={`translate(${k.col * SCALE}, ${rowY(k.row)})`}
                style={{ cursor: onKeySelect ? 'pointer' : 'default' }}
                onClick={() => onKeySelect?.(k)}
                className="group"
              >
                <title>
                  {remapped
                    ? `${k.label} → ${override}`
                    : builtIn
                      ? `${builtIn} (${legend?.label ?? k.label})`
                      : (legend?.label ?? k.label)}
                </title>
                <Cap
                  widthU={k.width}
                  isoEnter={k.shape === 'iso-enter'}
                  kind={kind}
                  fn={fnLayerActive}
                  color={color}
                  selected={isSelected}
                  hoverable={!!onKeySelect && !color}
                  legend={{
                    label: override ?? builtIn ?? legend?.label ?? k.label,
                    // A key relabeled from the device drops the printed extras.
                    sublabel:
                      remapped || builtIn ? undefined : legend ? legend.sublabel : k.sublabel,
                    altgr: remapped || builtIn ? undefined : legend?.altgr,
                  }}
                  remapped={remapped}
                  builtIn={!!builtIn}
                />
              </g>
            );
          })}

          {/* Keys the protocol can't address: drawn faded with a dashed edge. */}
          {layout.fixedKeys.map((f) => {
            const fl = f.usage !== undefined ? legends.byUsage[f.usage] : undefined;
            return (
              <g
                key={`fixed-${f.row}-${f.col}`}
                transform={`translate(${f.col * SCALE}, ${rowY(f.row)})`}
                style={{ cursor: 'help' }}
              >
                <title>{f.note}</title>
                <Cap
                  widthU={f.width}
                  kind="alpha"
                  fn={false}
                  selected={false}
                  hoverable={false}
                  dashed
                  legend={{
                    label: fl?.label ?? f.label,
                    sublabel: fl ? fl.sublabel : f.sublabel,
                    altgr: fl?.altgr,
                  }}
                />
              </g>
            );
          })}
          <Lcd {...layout.screen} />
        </g>
      </svg>
    </div>
  );
}

/** Legend for a key's default (printed) binding, if the set overrides it. */
function legendFor(legends: LegendSet, k: PhysicalKey): Legend | undefined {
  if (k.defaultBase.page !== 0) return undefined;
  return legends.byUsage[k.defaultBase.usageLow];
}

/** Alphanumerics and punctuation are light caps; Esc and Enter are accents. */
function capKind(k: PhysicalKey): CapKind {
  const u = k.defaultBase.page === 0 ? k.defaultBase.usageLow : 0;
  if (u === 0x29 || u === 0x28) return 'accent';
  const alpha = (u >= 0x04 && u <= 0x27) || (u >= 0x2d && u <= 0x38) || u === 0x2c || u === 0x64;
  return alpha ? 'alpha' : 'mod';
}

/** Rounded rect, or the ISO Enter "inverted L" when `step` is given. */
function capPath(
  l: number,
  t: number,
  r: number,
  b: number,
  rad: number,
  step?: { x: number; y: number }
): string {
  if (!step) {
    return [
      `M ${l + rad} ${t}`,
      `H ${r - rad}`,
      `Q ${r} ${t} ${r} ${t + rad}`,
      `V ${b - rad}`,
      `Q ${r} ${b} ${r - rad} ${b}`,
      `H ${l + rad}`,
      `Q ${l} ${b} ${l} ${b - rad}`,
      `V ${t + rad}`,
      `Q ${l} ${t} ${l + rad} ${t}`,
      'Z',
    ].join(' ');
  }
  // Top part spans l..r down to step.y; the lower part spans step.x..r to b.
  return [
    `M ${l + rad} ${t}`,
    `H ${r - rad}`,
    `Q ${r} ${t} ${r} ${t + rad}`,
    `V ${b - rad}`,
    `Q ${r} ${b} ${r - rad} ${b}`,
    `H ${step.x + rad}`,
    `Q ${step.x} ${b} ${step.x} ${b - rad}`,
    `V ${step.y + rad}`,
    `Q ${step.x} ${step.y} ${step.x - rad} ${step.y}`,
    `H ${l + rad}`,
    `Q ${l} ${step.y} ${l} ${step.y - rad}`,
    `V ${t + rad}`,
    `Q ${l} ${t} ${l + rad} ${t}`,
    'Z',
  ].join(' ');
}

/** Black or white, whichever reads better on a background color. */
function readableOn(hex: string): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex);
  if (!m) return '#111827';
  const n = parseInt(m[1]!, 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  return 0.299 * r + 0.587 * g + 0.114 * b > 150 ? '#111827' : '#ffffff';
}

function Cap({
  widthU,
  isoEnter = false,
  kind,
  fn,
  color,
  selected,
  hoverable,
  dashed = false,
  remapped = false,
  builtIn = false,
  legend,
}: {
  widthU: number;
  isoEnter?: boolean;
  kind: CapKind;
  fn: boolean;
  color?: string | undefined;
  selected: boolean;
  hoverable: boolean;
  dashed?: boolean;
  remapped?: boolean;
  /** Label is a built-in keyboard function (Fn layer); drawn in red. */
  builtIn?: boolean;
  legend: { label: string; sublabel?: string | undefined; altgr?: string | undefined };
}) {
  const g = GAP / 2;
  const w = widthU * SCALE;
  const h = (isoEnter ? 2 : 1) * UNIT;
  // Outer skirt.
  const l = g,
    t = g,
    r = w - g,
    b = h - g;
  const stepX = isoEnter ? (widthU - ISO_ENTER_BOTTOM) * SCALE + g : 0;
  const stepY = UNIT - g;
  const skirt = capPath(l, t, r, b, R_SKIRT, isoEnter ? { x: stepX, y: stepY } : undefined);
  // Top surface (the part you touch), inset more at the bottom for depth.
  const tl = l + INSET.x,
    tt = t + INSET.top,
    tr = r - INSET.x,
    tb = b - INSET.bottom;
  const top = capPath(
    tl,
    tt,
    tr,
    tb,
    R_TOP,
    isoEnter ? { x: stepX + INSET.x, y: stepY - INSET.bottom } : undefined
  );

  const palette = CAP_COLORS[kind];
  const topFill = color ?? (fn ? palette.fnTop : palette.top);
  const skirtFill = color ?? palette.skirt;
  const text = color
    ? readableOn(color)
    : remapped
      ? '#b4410f'
      : builtIn
        ? kind === 'accent'
          ? '#ff8a80'
          : '#c41a1a'
        : palette.text;
  const sub = color ? text : kind === 'accent' ? 'rgba(243,242,238,0.75)' : '#7a756b';

  // One character: large. Short names (F1, F10, DEL, FN): medium. Words: small caps.
  const len = [...legend.label].length;
  const size = len === 1 ? 14 : len <= 3 ? 11 : 8.5;
  const dual = !!legend.sublabel;
  // Legends sit on the top surface; the bottom of a dual legend aligns to the
  // top part (for ISO Enter that's the upper half).
  const lx = tl + 6;
  const labelBottom = (isoEnter ? stepY - INSET.bottom : tb) - 6;

  return (
    <g opacity={dashed ? 0.6 : 1}>
      <path d={skirt} fill={skirtFill} filter="url(#kbCapShadow)" />
      {color && <path d={skirt} fill="#000" opacity={0.22} />}
      <path
        d={top}
        fill={topFill}
        className={cn(
          hoverable && 'transition-[filter] duration-150 group-hover:brightness-[0.96]'
        )}
      />
      <path d={top} fill="url(#kbTopSheen)" style={{ pointerEvents: 'none' }} />
      {dashed && (
        <path d={skirt} fill="none" stroke="#9aa1ab" strokeWidth={1.2} strokeDasharray="4 3" />
      )}
      {selected && (
        <path
          d={capPath(
            l - 1.5,
            t - 1.5,
            r + 1.5,
            b + 1.5,
            R_SKIRT + 1.5,
            isoEnter ? { x: stepX - 1.5, y: stepY + 1.5 } : undefined
          )}
          fill="none"
          stroke="#ea580c"
          strokeWidth={2.5}
        />
      )}

      <g style={{ pointerEvents: 'none' }} className="select-none" fontFamily={FONT}>
        {dual ? (
          <>
            <text x={lx} y={tt + 15} fontSize={11} fill={sub}>
              {legend.sublabel}
            </text>
            <text x={lx} y={labelBottom} fontSize={12.5} fontWeight={600} fill={text}>
              {legend.label}
            </text>
          </>
        ) : (
          <text
            x={lx}
            y={tt + (size === 14 ? 16 : 13)}
            fontSize={size}
            fontWeight={600}
            letterSpacing={size === 8.5 ? 0.5 : 0}
            fill={text}
          >
            {legend.label}
          </text>
        )}
        {legend.altgr && (
          <text x={tr - 6} y={labelBottom} fontSize={10} textAnchor="end" fill={sub}>
            {legend.altgr}
          </text>
        )}
      </g>
    </g>
  );
}

/** The ND75's small LCD in the right column, showing the computer's clock. */
function Lcd({ col, y, width, height }: { col: number; y: number; width: number; height: number }) {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(t);
  }, []);
  const x = col * SCALE;
  const top = y * SCALE;
  const w = width * SCALE;
  const h = height * SCALE;
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  return (
    <g style={{ pointerEvents: 'none' }}>
      <title>LCD screen (not part of the keymap)</title>
      <rect x={x - 2} y={top - 2} width={w + 4} height={h + 4} rx={4} fill="#0b0c0e" />
      <rect
        x={x}
        y={top}
        width={w}
        height={h}
        rx={2.5}
        fill="#11151c"
        stroke="#2c323b"
        strokeWidth={0.8}
      />
      <text
        x={x + w / 2}
        y={top + h / 2 - 2}
        textAnchor="middle"
        fontSize={11}
        fontWeight={600}
        fill="#e7e5df"
        fontFamily={FONT}
      >
        {hh}
      </text>
      <text
        x={x + w / 2}
        y={top + h / 2 + 11}
        textAnchor="middle"
        fontSize={11}
        fontWeight={600}
        fill="#e7e5df"
        fontFamily={FONT}
      >
        {mm}
      </text>
    </g>
  );
}
