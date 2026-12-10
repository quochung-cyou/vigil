/**
 * The robot's planning grid (`NavMap`): run-length decoding and cell
 * lookups. Runs alternate free / occupied starting with free; cells are
 * row-major from the cell at `origin` (x east, y north).
 */
import type { NavMap } from '@/data/contract';
import type { Vec2 } from '@/lib/vec';

/** Decode to one byte per cell: 1 = occupied, 0 = free. Throws on a malformed map. */
export function decodeNavMap(map: NavMap): Uint8Array {
  const n = map.w * map.h;
  const cells = new Uint8Array(n);
  let at = 0;
  map.occupancy.split(',').forEach((run, i) => {
    const len = Number(run.trim());
    if (!Number.isInteger(len) || len < 0)
      throw new Error(`NavMap run ${i} is not a count: "${run}"`);
    if (i % 2 === 1) cells.fill(1, at, Math.min(n, at + len));
    at += len;
  });
  if (at !== n) throw new Error(`NavMap runs cover ${at} cells, the grid has ${n}.`);
  return cells;
}

/** Cell index of a floor point, or -1 outside the grid. */
export function cellIndex(map: NavMap, p: Vec2): number {
  const cx = Math.floor((p[0] - map.origin[0]) / map.res);
  const cy = Math.floor((p[1] - map.origin[1]) / map.res);
  if (cx < 0 || cy < 0 || cx >= map.w || cy >= map.h) return -1;
  return cy * map.w + cx;
}

/** Fraction of cells that are occupied (for a quick readout). */
export function occupiedFraction(cells: Uint8Array): number {
  let sum = 0;
  for (const c of cells) sum += c;
  return cells.length === 0 ? 0 : sum / cells.length;
}
