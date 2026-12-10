/**
 * Sequential colour for signal margin (dB above the receiver's sensitivity).
 *
 * One hue, the dataviz reference blue ramp (steps 100-700; the site's first series colour
 * #3987e5 is its step 400; the perception page's --seq-0 … --seq-12 are the same steps). On
 * the dark surface the anchor flips: little margin is the dark step that recedes into the
 * surface, much margin the light step.
 */
import type { Domain } from '@/charts/scale';

/** Ramp steps 700 -> 100 (dark to light). */
export const MARGIN_RAMP = [
  '#0d366b',
  '#104281',
  '#184f95',
  '#1c5cab',
  '#256abf',
  '#2a78d6',
  '#3987e5',
  '#5598e7',
  '#6da7ec',
  '#86b6ef',
  '#9ec5f4',
  '#b7d3f6',
  '#cde2fb',
] as const;

/** The scale's ends and ticks fall on whole multiples of this many dB [D]. */
export const MARGIN_TICK_DB = 10;

/**
 * The heat map's scale, dB above sensitivity: every cell of every height (NaN = no data),
 * out to the nearest whole ticks, so one scale holds all heights and no cell is clamped.
 */
export function marginDomain(marginDb: readonly Float32Array[]): Domain {
  let lo = Infinity;
  let hi = -Infinity;
  for (const m of marginDb)
    for (const v of m) {
      if (Number.isNaN(v)) continue;
      if (v < lo) lo = v;
      if (v > hi) hi = v;
    }
  if (lo > hi) return [0, MARGIN_TICK_DB];
  const a = Math.floor(lo / MARGIN_TICK_DB) * MARGIN_TICK_DB;
  const b = Math.ceil(hi / MARGIN_TICK_DB) * MARGIN_TICK_DB;
  return [a, b > a ? b : a + MARGIN_TICK_DB];
}

/** The legend's ticks: every MARGIN_TICK_DB from one end of the domain to the other. */
export function marginTicks([lo, hi]: Domain): number[] {
  const ticks: number[] = [];
  for (let v = lo; v <= hi + 1e-9; v += MARGIN_TICK_DB) ticks.push(v);
  return ticks;
}

function rgb(hex: string): [number, number, number] {
  const n = Number.parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

const STEPS: readonly (readonly [number, number, number])[] = MARGIN_RAMP.map(rgb);
const BLACK = [0, 0, 0] as const;

/** sRGB bytes for a margin, interpolated between adjacent ramp steps; clamped to the domain. */
export function marginColor(
  marginDb: number,
  [lo, hi]: Domain,
  out: Uint8Array | number[],
  offset = 0,
): void {
  const t = Math.min(1, Math.max(0, (marginDb - lo) / (hi - lo))) * (STEPS.length - 1);
  const i = Math.min(STEPS.length - 2, Math.floor(t));
  const f = t - i;
  const [ar, ag, ab] = STEPS[i] ?? BLACK;
  const [br, bg, bb] = STEPS[i + 1] ?? BLACK;
  out[offset] = Math.round(ar + (br - ar) * f);
  out[offset + 1] = Math.round(ag + (bg - ag) * f);
  out[offset + 2] = Math.round(ab + (bb - ab) * f);
}

/** Relative luminance (WCAG) of an sRGB colour; used to check the ramp is monotonic. */
export function luminance(hex: string): number {
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const [r, g, b] = rgb(hex);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}
