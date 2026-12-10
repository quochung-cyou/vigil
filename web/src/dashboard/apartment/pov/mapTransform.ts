/** World floor plan → canvas pixels for a top-down map (y north is up on screen). */
import type { Bounds2 } from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';

export interface MapTransform {
  scale: number;
  toPx: (p: Vec2) => Vec2;
}

export function mapTransform(
  bounds: Bounds2,
  width: number,
  height: number,
  pad = 10,
): MapTransform {
  const w = Math.max(1e-6, bounds.maxX - bounds.minX);
  const h = Math.max(1e-6, bounds.maxY - bounds.minY);
  const scale = Math.min((width - 2 * pad) / w, (height - 2 * pad) / h);
  const ox = (width - w * scale) / 2;
  const oy = (height - h * scale) / 2;
  return {
    scale,
    toPx: ([x, y]) => [ox + (x - bounds.minX) * scale, height - oy - (y - bounds.minY) * scale],
  };
}
