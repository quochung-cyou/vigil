/** Floor-plan geometry on `[x, y]` points (world frame, metres). */
import type { Vec2 } from './vec';

export interface Bounds2 {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

export function boundsOf(points: readonly Vec2[]): Bounds2 {
  const b: Bounds2 = { minX: Infinity, minY: Infinity, maxX: -Infinity, maxY: -Infinity };
  for (const [x, y] of points) {
    if (x < b.minX) b.minX = x;
    if (y < b.minY) b.minY = y;
    if (x > b.maxX) b.maxX = x;
    if (y > b.maxY) b.maxY = y;
  }
  return b;
}

export function boundsCenter(b: Bounds2): Vec2 {
  return [(b.minX + b.maxX) / 2, (b.minY + b.maxY) / 2];
}

/** Signed area (positive for counter-clockwise polygons). */
export function signedArea(polygon: readonly Vec2[]): number {
  let area = 0;
  for (let i = 0; i < polygon.length; i++) {
    const a = polygon[i];
    const b = polygon[(i + 1) % polygon.length];
    if (!a || !b) continue;
    area += a[0] * b[1] - b[0] * a[1];
  }
  return area / 2;
}

/** Area-weighted centroid; falls back to the vertex mean for degenerate polygons. */
export function centroid(polygon: readonly Vec2[]): Vec2 {
  const area = signedArea(polygon);
  if (Math.abs(area) < 1e-9) {
    const n = Math.max(1, polygon.length);
    let sx = 0;
    let sy = 0;
    for (const [x, y] of polygon) {
      sx += x;
      sy += y;
    }
    return [sx / n, sy / n];
  }
  let cx = 0;
  let cy = 0;
  for (let i = 0; i < polygon.length; i++) {
    const a = polygon[i];
    const b = polygon[(i + 1) % polygon.length];
    if (!a || !b) continue;
    const cross = a[0] * b[1] - b[0] * a[1];
    cx += (a[0] + b[0]) * cross;
    cy += (a[1] + b[1]) * cross;
  }
  return [cx / (6 * area), cy / (6 * area)];
}

/** Even-odd point-in-polygon test (points exactly on an edge may go either way). */
export function pointInPolygon(p: Vec2, polygon: readonly Vec2[]): boolean {
  let inside = false;
  for (let i = 0, j = polygon.length - 1; i < polygon.length; j = i++) {
    const a = polygon[i];
    const b = polygon[j];
    if (!a || !b) continue;
    const crosses = a[1] > p[1] !== b[1] > p[1];
    if (crosses && p[0] < ((b[0] - a[0]) * (p[1] - a[1])) / (b[1] - a[1]) + a[0]) {
      inside = !inside;
    }
  }
  return inside;
}

/** Distance from point p to segment ab. */
export function distanceToSegment(p: Vec2, a: Vec2, b: Vec2): number {
  const dx = b[0] - a[0];
  const dy = b[1] - a[1];
  const len2 = dx * dx + dy * dy;
  const t =
    len2 === 0 ? 0 : Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2));
  return Math.hypot(p[0] - (a[0] + t * dx), p[1] - (a[1] + t * dy));
}

export function rotate2(v: Vec2, angle: number): Vec2 {
  const c = Math.cos(angle);
  const s = Math.sin(angle);
  return [v[0] * c - v[1] * s, v[0] * s + v[1] * c];
}

export function add2(a: Vec2, b: Vec2): Vec2 {
  return [a[0] + b[0], a[1] + b[1]];
}

export function sub2(a: Vec2, b: Vec2): Vec2 {
  return [a[0] - b[0], a[1] - b[1]];
}

export function scale2(v: Vec2, k: number): Vec2 {
  return [v[0] * k, v[1] * k];
}

export function dot2(a: Vec2, b: Vec2): number {
  return a[0] * b[0] + a[1] * b[1];
}

export function length2(v: Vec2): number {
  return Math.hypot(v[0], v[1]);
}

export function normalize2(v: Vec2): Vec2 {
  const len = length2(v);
  return len === 0 ? [0, 0] : [v[0] / len, v[1] / len];
}

/**
 * Offset a simple polygon outward by `d` (inward for negative d) with mitred
 * corners. Works for either winding.
 */
export function offsetPolygon(polygon: readonly Vec2[], d: number): Vec2[] {
  const n = polygon.length;
  const sign = signedArea(polygon) >= 0 ? 1 : -1;
  return polygon.map((p, i) => {
    const prev = polygon[(i - 1 + n) % n] ?? p;
    const next = polygon[(i + 1) % n] ?? p;
    const e1 = normalize2(sub2(p, prev));
    const e2 = normalize2(sub2(next, p));
    // Outward normals of the two edges (right-hand normals for CCW).
    const n1: Vec2 = [e1[1] * sign, -e1[0] * sign];
    const n2: Vec2 = [e2[1] * sign, -e2[0] * sign];
    const bis = normalize2(add2(n1, n2));
    const cos = dot2(bis, n1);
    const k = Math.abs(cos) < 1e-6 ? d : d / cos;
    return add2(p, scale2(bis, k));
  });
}

/** Unit vector for a heading (counter-clockwise from +x). */
export function headingVector(yawRad: number): Vec2 {
  return [Math.cos(yawRad), Math.sin(yawRad)];
}
