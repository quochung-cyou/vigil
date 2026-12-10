/**
 * Where the resident walked over the day, as a floor heat map (visual audit,
 * Day): metres walked per floor cell, from the apartment's day frames
 * (simulation positions, labelled as such on the page). Only the stretches
 * between consecutive frames in which the resident walks count. Pure.
 */
import type { Layout, WorldFrame } from '@/data/contract';
import { boundsOf } from '@/lib/geometry2d';

/** Heat-map cell size, metres [D]: about a footstep. */
export const CELL_M = 0.1;
/** Sample step along each walked stretch, metres [D]: half a cell. */
const STEP_M = 0.05;

export interface WalkHeat {
  /** Lower-left corner of cell (0, 0) on the floor plan, metres. */
  origin: [number, number];
  cols: number;
  rows: number;
  /** Metres walked per cell, row-major (row = y). */
  metres: Float32Array;
  /** Total metres the frames account for. */
  totalM: number;
}

const WALKING = new Set(['Walking', 'WalkingWithAid']);

export function walkHeat(
  frames: readonly WorldFrame[],
  layout: Layout,
  residentId: string,
  window?: { from: number; to: number },
): WalkHeat {
  const b = boundsOf(layout.rooms.flatMap((r) => r.polygon));
  const cols = Math.max(1, Math.ceil((b.maxX - b.minX) / CELL_M));
  const rows = Math.max(1, Math.ceil((b.maxY - b.minY) / CELL_M));
  const metres = new Float32Array(cols * rows);
  let totalM = 0;
  let prev: { x: number; y: number; walking: boolean } | null = null;
  for (const f of frames) {
    if (window && (f.t < window.from || f.t > window.to)) {
      prev = null;
      continue;
    }
    const p = f.people.find((q) => q.id === residentId);
    if (!p) {
      prev = null;
      continue;
    }
    const cur = { x: p.position[0], y: p.position[1], walking: WALKING.has(p.truthState) };
    if (prev && prev.walking && cur.walking) {
      const len = Math.hypot(cur.x - prev.x, cur.y - prev.y);
      const n = Math.max(1, Math.ceil(len / STEP_M));
      for (let i = 0; i < n; i++) {
        const u = (i + 0.5) / n;
        const cx = Math.floor((prev.x + (cur.x - prev.x) * u - b.minX) / CELL_M);
        const cy = Math.floor((prev.y + (cur.y - prev.y) * u - b.minY) / CELL_M);
        if (cx >= 0 && cx < cols && cy >= 0 && cy < rows) {
          const k = cy * cols + cx;
          metres[k] = (metres[k] ?? 0) + len / n;
        }
      }
      totalM += len;
    }
    prev = cur;
  }
  return { origin: [b.minX, b.minY], cols, rows, metres, totalM };
}
