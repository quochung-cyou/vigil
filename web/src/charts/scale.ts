/** Linear scales and "nice" ticks for the hand-built SVG charts. */

export type Domain = readonly [number, number];

export interface LinearScale {
  (value: number): number;
  readonly domain: Domain;
  readonly range: Domain;
  invert(pixel: number): number;
}

export function linearScale(domain: Domain, range: Domain): LinearScale {
  const [d0, d1] = domain;
  const [r0, r1] = range;
  const k = d1 === d0 ? 0 : (r1 - r0) / (d1 - d0);
  const scale = ((value: number) => r0 + (value - d0) * k) as LinearScale;
  return Object.assign(scale, {
    domain,
    range,
    invert: (pixel: number) => (k === 0 ? d0 : d0 + (pixel - r0) / k),
  });
}

/** A round step (1, 2, 2.5, 5 × 10ⁿ) giving about `count` intervals over `span`. */
export function niceStep(span: number, count: number): number {
  if (!(span > 0) || count <= 0) return 1;
  const raw = span / count;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const norm = raw / mag;
  const nice = norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10;
  return nice * mag;
}

/** Ticks at multiples of a nice step that lie inside [min, max]. */
export function niceTicks(min: number, max: number, count = 5): number[] {
  if (!Number.isFinite(min) || !Number.isFinite(max)) return [];
  if (min === max) return [min];
  const lo = Math.min(min, max);
  const hi = Math.max(min, max);
  const step = niceStep(hi - lo, count);
  const first = Math.ceil(lo / step - 1e-9) * step;
  const ticks: number[] = [];
  for (let v = first; v <= hi + step * 1e-9; v += step) {
    ticks.push(Number(v.toFixed(10)));
  }
  return ticks;
}

/** Digits after the point in a step (0.25: 2). */
function decimals(step: number): number {
  const s = String(Number(step.toFixed(10)));
  return s.includes('.') ? s.length - s.indexOf('.') - 1 : 0;
}

/**
 * niceTicks with `count` intervals or fewer, as many as leave each label its room along a `px`
 * long axis: the spacing between two ticks at least `room(v)` (the label's width and a gap) for
 * every tick. SVG text does not make way for its neighbour: a narrow chart with every tick of a
 * wide one printed "0.00.20.40.60.81.0" (#260, the perception page on a phone). A step with more
 * decimals than `count`'s own is passed over (0.25 where 0.2 was: a label that shows one decimal
 * would print 0.3); at the least, one interval.
 */
export function fittingTicks(
  min: number,
  max: number,
  count: number,
  px: number,
  room: (v: number) => number,
): number[] {
  const span = Math.abs(max - min);
  if (!(span > 0)) return niceTicks(min, max, count);
  const places = decimals(niceStep(span, count));
  for (let n = count; n >= 1; n -= 1) {
    const step = niceStep(span, n);
    if (decimals(step) > places) continue;
    const ticks = niceTicks(min, max, n);
    if (ticks.length < 2 || ticks.every((v) => room(v) <= (px * step) / span)) return ticks;
  }
  return niceTicks(min, max, 1);
}

/** Widen [min, max] outward to nice step boundaries (with optional padding). */
export function niceDomain(min: number, max: number, count = 5, pad = 0): Domain {
  if (!Number.isFinite(min) || !Number.isFinite(max)) return [0, 1];
  let lo = Math.min(min, max);
  let hi = Math.max(min, max);
  if (lo === hi) {
    lo -= 1;
    hi += 1;
  }
  const span = hi - lo;
  lo -= span * pad;
  hi += span * pad;
  const step = niceStep(hi - lo, count);
  return [Math.floor(lo / step) * step, Math.ceil(hi / step) * step];
}

/** Extent of a list of numbers, ignoring non-finite values. */
export function extent(values: Iterable<number>): Domain | null {
  let lo = Infinity;
  let hi = -Infinity;
  for (const v of values) {
    if (!Number.isFinite(v)) continue;
    if (v < lo) lo = v;
    if (v > hi) hi = v;
  }
  return lo <= hi ? [lo, hi] : null;
}
