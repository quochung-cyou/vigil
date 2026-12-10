/** Small, allocation-free numeric helpers shared by the data layer and the scene. */

export const TAU = Math.PI * 2;

export function clamp(value: number, min: number, max: number): number {
  return value < min ? min : value > max ? max : value;
}

export function clamp01(value: number): number {
  return clamp(value, 0, 1);
}

export function lerp(a: number, b: number, alpha: number): number {
  return a + (b - a) * alpha;
}

/** Where `value` sits between `a` and `b` (0 at a, 1 at b). Returns 0 for an empty span. */
export function invLerp(a: number, b: number, value: number): number {
  return a === b ? 0 : (value - a) / (b - a);
}

/** Wrap an angle to (-π, π]. */
export function wrapAngle(angle: number): number {
  const wrapped = ((((angle + Math.PI) % TAU) + TAU) % TAU) - Math.PI;
  return wrapped === -Math.PI ? Math.PI : wrapped;
}

/** Interpolate between two headings along the shortest arc ("slerp" for a yaw angle). */
export function lerpAngle(a: number, b: number, alpha: number): number {
  return wrapAngle(a + wrapAngle(b - a) * alpha);
}

/** Hermite smoothstep between edges e0 and e1. */
export function smoothstep(e0: number, e1: number, x: number): number {
  const t = clamp01(invLerp(e0, e1, x));
  return t * t * (3 - 2 * t);
}

/**
 * Frame-rate independent exponential approach of `current` toward `target`.
 * `lambda` is the rate in 1/s (larger is snappier).
 */
export function damp(current: number, target: number, lambda: number, dtS: number): number {
  return lerp(current, target, 1 - Math.exp(-lambda * dtS));
}

export function approxEqual(a: number, b: number, epsilon = 1e-6): boolean {
  return Math.abs(a - b) <= epsilon;
}

export function degToRad(deg: number): number {
  return (deg * Math.PI) / 180;
}

export function mean(values: readonly number[]): number {
  if (values.length === 0) return Number.NaN;
  let sum = 0;
  for (const v of values) sum += v;
  return sum / values.length;
}

/** Linear-interpolated quantile (q in [0, 1]) of an unsorted list. */
export function quantile(values: readonly number[], q: number): number {
  if (values.length === 0) return Number.NaN;
  const sorted = [...values].sort((a, b) => a - b);
  const pos = clamp01(q) * (sorted.length - 1);
  const lo = Math.floor(pos);
  const hi = Math.ceil(pos);
  return lerp(sorted[lo] ?? Number.NaN, sorted[hi] ?? Number.NaN, pos - lo);
}
