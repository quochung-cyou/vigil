/**
 * Where the corridor's night guide lights sit (pure): small recessed step
 * lights low on both long walls, every SPACING_M, the way care-home
 * corridors are lit at night [D].
 */
import type { Bounds2 } from '@/data/home/wingDerive';

export const GUIDE_SPACING_M = 1.5;
export const GUIDE_INSET_M = 0.04;
/** Clear of the corridor's ends (doors to the shared rooms), metres. */
export const GUIDE_END_GAP_M = 0.6;

export interface GuideLight {
  /** Floor-plan position (world metres). */
  x: number;
  y: number;
  /** The light runs along the wall: world x ("x") or world y ("y"). */
  along: 'x' | 'y';
}

export function guideLights(corridor: Bounds2): GuideLight[] {
  const sx = corridor.max[0] - corridor.min[0];
  const sy = corridor.max[1] - corridor.min[1];
  const alongY = sy >= sx;
  const [lo, hi] = alongY
    ? [corridor.min[1] + GUIDE_END_GAP_M, corridor.max[1] - GUIDE_END_GAP_M]
    : [corridor.min[0] + GUIDE_END_GAP_M, corridor.max[0] - GUIDE_END_GAP_M];
  const walls = alongY
    ? [corridor.min[0] + GUIDE_INSET_M, corridor.max[0] - GUIDE_INSET_M]
    : [corridor.min[1] + GUIDE_INSET_M, corridor.max[1] - GUIDE_INSET_M];
  const n = Math.max(0, Math.floor((hi - lo) / GUIDE_SPACING_M) + 1);
  const start = lo + (hi - lo - (n - 1) * GUIDE_SPACING_M) / 2;
  const out: GuideLight[] = [];
  for (const w of walls) {
    for (let i = 0; i < n; i += 1) {
      const s = start + i * GUIDE_SPACING_M;
      out.push(alongY ? { x: w, y: s, along: 'y' } : { x: s, y: w, along: 'x' });
    }
  }
  return out;
}
