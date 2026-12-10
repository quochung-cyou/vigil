/**
 * The route a leg takes between two anchor points (three.js scene frame,
 * y up), by medium [D]: a cable runs up to the ceiling, along it and down;
 * a board trace hugs the lower of its two ends; a hop on the die arcs just
 * above it; a radio link arcs through the air. And where along a whole flow
 * a call is: every leg gets the same share of the trip, so the millimetre
 * hop on the die is as visible up close as the metres of cable from afar.
 * Pure.
 */
import { Vector3 } from 'three';
import type { LegKind } from '@/data/system/systemModel';

/** Ceiling cable run: this far below the ceiling, metres [D]. */
export const CABLE_DROP_M = 0.012;

/** Points of one leg from `a` to `b` (both included), written into `out` (reused vectors). */
export function legRoute(kind: LegKind, a: Vector3, b: Vector3, ceilingY: number, out: Vector3[]): number {
  let n = 0;
  const put = (x: number, y: number, z: number) => {
    const v = out[n] ?? (out[n] = new Vector3());
    v.set(x, y, z);
    n += 1;
  };
  const d = a.distanceTo(b);
  switch (kind) {
    case 'cable': {
      if (d < 0.3) {
        // Inside one device: a short sagging run.
        put(a.x, a.y, a.z);
        put((a.x + b.x) / 2, Math.min(a.y, b.y) - d * 0.15, (a.z + b.z) / 2);
        put(b.x, b.y, b.z);
        break;
      }
      const run = ceilingY - CABLE_DROP_M;
      put(a.x, a.y, a.z);
      put(a.x, run, a.z);
      put(b.x, run, a.z);
      put(b.x, run, b.z);
      put(b.x, b.y, b.z);
      break;
    }
    case 'trace': {
      const y = Math.min(a.y, b.y);
      put(a.x, a.y, a.z);
      put(a.x, y, a.z);
      put(b.x, y, a.z);
      put(b.x, y, b.z);
      put(b.x, b.y, b.z);
      break;
    }
    case 'die': {
      const lift = Math.max(0.0015, d * 0.35);
      put(a.x, a.y, a.z);
      put(a.x + (b.x - a.x) * 0.25, Math.max(a.y, b.y) + lift * 0.8, a.z + (b.z - a.z) * 0.25);
      put((a.x + b.x) / 2, Math.max(a.y, b.y) + lift, (a.z + b.z) / 2);
      put(a.x + (b.x - a.x) * 0.75, Math.max(a.y, b.y) + lift * 0.8, a.z + (b.z - a.z) * 0.75);
      put(b.x, b.y, b.z);
      break;
    }
    case 'radio': {
      const steps = 12;
      const lift = d * 0.18;
      for (let i = 0; i <= steps; i++) {
        const t = i / steps;
        put(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t + lift * 4 * t * (1 - t), a.z + (b.z - a.z) * t);
      }
      break;
    }
  }
  return n;
}

/** Length of a polyline of `n` points. */
export function polylineLength(p: readonly Vector3[], n: number): number {
  let s = 0;
  for (let i = 1; i < n; i++) s += (p[i] as Vector3).distanceTo(p[i - 1] as Vector3);
  return s;
}

/** The point at fraction `t` (0 … 1, by length) along a polyline of `n` points. */
export function alongPolyline(p: readonly Vector3[], n: number, t: number, out: Vector3): Vector3 {
  if (n === 0) return out.set(0, 0, 0);
  const total = polylineLength(p, n);
  let left = Math.min(1, Math.max(0, t)) * total;
  for (let i = 1; i < n; i++) {
    const a = p[i - 1] as Vector3;
    const b = p[i] as Vector3;
    const seg = a.distanceTo(b);
    if (left <= seg || i === n - 1) return out.copy(a).lerp(b, seg > 0 ? Math.min(1, left / seg) : 0);
    left -= seg;
  }
  return out.copy(p[n - 1] as Vector3);
}

/** Which leg a call is on at `progress` (0 … 1 over the whole flow) and how far along it: equal shares. */
export function legAt(progress: number, legs: number): { leg: number; t: number } {
  const x = Math.min(0.999999, Math.max(0, progress)) * legs;
  const leg = Math.floor(x);
  return { leg, t: x - leg };
}
