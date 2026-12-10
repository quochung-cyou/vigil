/**
 * The enclosed spaces of a building that are no room in its layout: the
 * gaps between neighbouring apartments' walls and the closed service corner
 * of the standard apartment (no door). Pure.
 *
 * Without them the model shows holes there (no slab, no floor), and every
 * wall between two apartments counts as exterior (a room on one side only:
 * apartment/wallGeometry.classifyWall), so walls facing away from the
 * camera stay full height and hide the neighbouring apartment. As rooms of
 * the drawn layout (unnamed, vinyl floor), the floor is drawn and those
 * walls are cut like any interior wall.
 *
 * Method: rooms and walls are rasterised on a GRID_M grid. The outside is
 * flooded from the border with rooms and walls grown by SLOT_CLOSE cells (a
 * morphological closing), so narrow cavities open at the facade stay
 * inside; the remaining open cells are enclosed voids, merged into
 * rectangles.
 */
import type { Layout, Room, Wall } from '@/data/contract';
import { pointInPolygon } from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';

export const GRID_M = 0.05;
/** Margin around the walls' bounding box, so the flood fill can go round the building. */
const MARGIN_M = 0.5;
/** Slots up to 2 × this many cells (0.3 m) wide are cavities, closed at the facade [D]. */
const SLOT_CLOSE = 3;

/** Cells within `r` cells (Chebyshev) of a set cell, separably (rows, then columns). */
function boxDilate(src: Uint8Array, nx: number, ny: number, r: number): Uint8Array {
  const rows = new Uint8Array(nx * ny);
  for (let j = 0; j < ny; j += 1) {
    let last = -Infinity;
    for (let i = 0; i < nx; i += 1) {
      if (src[j * nx + i]) last = i;
      if (i - last <= r) rows[j * nx + i] = 1;
    }
    last = Infinity;
    for (let i = nx - 1; i >= 0; i -= 1) {
      if (src[j * nx + i]) last = i;
      if (last - i <= r) rows[j * nx + i] = 1;
    }
  }
  const out = new Uint8Array(nx * ny);
  for (let i = 0; i < nx; i += 1) {
    let last = -Infinity;
    for (let j = 0; j < ny; j += 1) {
      if (rows[j * nx + i]) last = j;
      if (j - last <= r) out[j * nx + i] = 1;
    }
    last = Infinity;
    for (let j = ny - 1; j >= 0; j -= 1) {
      if (rows[j * nx + i]) last = j;
      if (last - j <= r) out[j * nx + i] = 1;
    }
  }
  return out;
}

function distToSegment(p: Vec2, a: Vec2, b: Vec2): number {
  const dx = b[0] - a[0];
  const dy = b[1] - a[1];
  const len2 = dx * dx + dy * dy;
  const k =
    len2 > 0 ? Math.max(0, Math.min(1, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2)) : 0;
  return Math.hypot(p[0] - (a[0] + k * dx), p[1] - (a[1] + k * dy));
}

/** Rectangles (cell-aligned, world metres) of the enclosed spaces that are no room. */
export function enclosedVoids(rooms: readonly Room[], walls: readonly Wall[]): [Vec2, Vec2][] {
  if (walls.length === 0) return [];
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const w of walls) {
    for (const p of [w.a, w.b]) {
      minX = Math.min(minX, p[0]);
      minY = Math.min(minY, p[1]);
      maxX = Math.max(maxX, p[0]);
      maxY = Math.max(maxY, p[1]);
    }
  }
  minX -= MARGIN_M;
  minY -= MARGIN_M;
  maxX += MARGIN_M;
  maxY += MARGIN_M;
  const nx = Math.ceil((maxX - minX) / GRID_M);
  const ny = Math.ceil((maxY - minY) / GRID_M);
  // 0 open, 1 room, 2 wall, 3 outside.
  const cell = new Uint8Array(nx * ny);
  const centre = (i: number, j: number): Vec2 => [
    minX + (i + 0.5) * GRID_M,
    minY + (j + 0.5) * GRID_M,
  ];
  const range = (lo: number, hi: number, min: number, n: number): [number, number] => [
    Math.max(0, Math.floor((lo - min) / GRID_M)),
    Math.min(n - 1, Math.ceil((hi - min) / GRID_M)),
  ];

  for (const r of rooms) {
    const xs = r.polygon.map((p) => p[0]);
    const ys = r.polygon.map((p) => p[1]);
    const [i0, i1] = range(Math.min(...xs), Math.max(...xs), minX, nx);
    const [j0, j1] = range(Math.min(...ys), Math.max(...ys), minY, ny);
    for (let j = j0; j <= j1; j += 1) {
      for (let i = i0; i <= i1; i += 1)
        if (pointInPolygon(centre(i, j), r.polygon)) cell[j * nx + i] = 1;
    }
  }
  for (const w of walls) {
    const half = w.thicknessM / 2;
    const [i0, i1] = range(
      Math.min(w.a[0], w.b[0]) - half,
      Math.max(w.a[0], w.b[0]) + half,
      minX,
      nx,
    );
    const [j0, j1] = range(
      Math.min(w.a[1], w.b[1]) - half,
      Math.max(w.a[1], w.b[1]) + half,
      minY,
      ny,
    );
    for (let j = j0; j <= j1; j += 1) {
      for (let i = i0; i <= i1; i += 1) {
        const k = j * nx + i;
        if (cell[k] === 0 && distToSegment(centre(i, j), w.a, w.b) <= half) cell[k] = 2;
      }
    }
  }
  // Flood the outside from the border, over cells away from rooms and walls by more than
  // SLOT_CLOSE cells: a slot narrower than twice that (a cavity between two apartments'
  // walls, open at the facade) is closed at its mouth and stays inside.
  const blocked = new Uint8Array(nx * ny);
  for (let k = 0; k < nx * ny; k += 1) blocked[k] = cell[k] === 0 ? 0 : 1;
  const grown = boxDilate(blocked, nx, ny, SLOT_CLOSE);
  const reached = new Uint8Array(nx * ny);
  const stack: number[] = [];
  const push = (i: number, j: number) => {
    const k = j * nx + i;
    if (!grown[k] && !reached[k]) {
      reached[k] = 1;
      stack.push(k);
    }
  };
  for (let i = 0; i < nx; i += 1) {
    push(i, 0);
    push(i, ny - 1);
  }
  for (let j = 0; j < ny; j += 1) {
    push(0, j);
    push(nx - 1, j);
  }
  while (stack.length) {
    const k = stack.pop() as number;
    const i = k % nx;
    const j = (k - i) / nx;
    if (i > 0) push(i - 1, j);
    if (i < nx - 1) push(i + 1, j);
    if (j > 0) push(i, j - 1);
    if (j < ny - 1) push(i, j + 1);
  }
  // Grow the outside back by the same distance (the rim along the facade is outside too).
  const outside = boxDilate(reached, nx, ny, SLOT_CLOSE);
  for (let k = 0; k < nx * ny; k += 1) if (cell[k] === 0 && outside[k]) cell[k] = 3;
  // Merge the enclosed open cells (still 0) into rectangles: row runs, extended downward.
  const used = new Uint8Array(nx * ny);
  const out: [Vec2, Vec2][] = [];
  for (let j = 0; j < ny; j += 1) {
    for (let i = 0; i < nx; i += 1) {
      if (cell[j * nx + i] !== 0 || used[j * nx + i]) continue;
      let i1 = i;
      while (i1 + 1 < nx && cell[j * nx + i1 + 1] === 0 && !used[j * nx + i1 + 1]) i1 += 1;
      let j1 = j;
      const rowFree = (jj: number) => {
        for (let ii = i; ii <= i1; ii += 1)
          if (cell[jj * nx + ii] !== 0 || used[jj * nx + ii]) return false;
        return true;
      };
      while (j1 + 1 < ny && rowFree(j1 + 1)) j1 += 1;
      for (let jj = j; jj <= j1; jj += 1)
        for (let ii = i; ii <= i1; ii += 1) used[jj * nx + ii] = 1;
      out.push([
        [minX + i * GRID_M, minY + j * GRID_M],
        [minX + (i1 + 1) * GRID_M, minY + (j1 + 1) * GRID_M],
      ]);
    }
  }
  return out;
}

/** The layout to draw: its rooms plus the enclosed voids as unnamed service spaces. */
export function withEnclosedVoids(layout: Layout): Layout {
  const voids: Room[] = enclosedVoids(layout.rooms, layout.walls).map(([a, b], i) => ({
    id: `void-${i}`,
    name: '',
    kind: 'Hallway',
    polygon: [
      [a[0], a[1]],
      [b[0], a[1]],
      [b[0], b[1]],
      [a[0], b[1]],
    ],
    floor: 'Vinyl',
  }));
  return { ...layout, rooms: [...layout.rooms, ...voids] };
}
