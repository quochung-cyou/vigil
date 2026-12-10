/**
 * Point bookkeeping for the fat-line primitives: value keys (so a static
 * line rebuilds its geometry only when coordinates actually change) and an
 * allocation-free polyline → segment writer for lines updated every frame.
 */
import type { Vector3 } from 'three';

/** A scene-space point: a tuple or a three.js vector. */
export type LinePoint = readonly [number, number, number] | Vector3;

function isVector3(p: LinePoint): p is Vector3 {
  return (p as Partial<Vector3>).isVector3 === true;
}

function xyz(p: LinePoint): [number, number, number] {
  if (isVector3(p)) return [p.x, p.y, p.z];
  return [p[0], p[1], p[2]];
}

/** Value key of a polyline at 0.1 mm resolution; equal keys draw the same line. */
export function pointsKey(points: readonly LinePoint[]): string {
  let key = '';
  for (const p of points) {
    const [x, y, z] = xyz(p);
    key += `${x.toFixed(4)},${y.toFixed(4)},${z.toFixed(4)};`;
  }
  return key;
}

/** Flat [x0, y0, z0, x1, …] of a polyline. */
export function flatPositions(points: readonly LinePoint[]): number[] {
  const out: number[] = [];
  for (const p of points) out.push(...xyz(p));
  return out;
}

/**
 * Write the first `count` points of a flat xyz polyline as line segments
 * (start, end; 6 floats each) into `out`, which holds `out.length / 6`
 * segments at most. Returns the number of segments written (0 for fewer
 * than two points). Allocates nothing.
 */
export function writeSegments(out: Float32Array, points: ArrayLike<number>, count: number): number {
  const capacity = Math.floor(out.length / 6);
  const available = Math.floor(points.length / 3);
  const segments = Math.max(0, Math.min(count, available) - 1);
  const n = Math.min(segments, capacity);
  for (let i = 0; i < n; i += 1) {
    const a = i * 3;
    const o = i * 6;
    out[o] = points[a] ?? 0;
    out[o + 1] = points[a + 1] ?? 0;
    out[o + 2] = points[a + 2] ?? 0;
    out[o + 3] = points[a + 3] ?? 0;
    out[o + 4] = points[a + 4] ?? 0;
    out[o + 5] = points[a + 5] ?? 0;
  }
  return n;
}
