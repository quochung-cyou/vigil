/**
 * A registered sensor's coverage on the robot's map (pure, map frame, z up).
 *
 * What the sensor sees from its registered pose (position and image basis,
 * `RegisteredSensor`), inside its own field of view and range (the device's
 * field in vigil-hw's assembly export), with the map's walls (cut where the
 * robot saw a doorway open) and furniture as vertical prisms in the way.
 * The floor footprint tells the surface cells the sensor sees from those in
 * its field that something hides: a bed corner behind the wardrobe reads as
 * hidden, never as covered. The volume is the field cut where each of its
 * rays first meets the floor, a prism or the ceiling.
 *
 * Fields are rectilinear (a frustum of `hFovDeg` × `vFovDeg`) or circular (a
 * cone of half-angle `hFovDeg` / 2), as the export draws them (the half-angle
 * capped at 85°, as `frustumCorners`).
 */
import type { AsmField, SiteMap } from '@/data/contract';
import type { Vec2, Vec3 } from '@/lib/vec';
import { decodeOccupancy } from '@/scene/mapping/replayFormat';
import { norm, toLocal, type SensorBasis } from './frustumGeometry';

/** What a coverage uses of the device's field (vigil-hw `AsmField`). */
export type Field = Pick<AsmField, 'kind' | 'hFovDeg' | 'vFovDeg' | 'rangeM'>;

/** A vertical prism, `bottom` to `top` above the floor (m): a piece of wall or furniture. */
export interface Prism {
  centre: Vec2;
  half: Vec2;
  yaw: number;
  bottom: number;
  top: number;
}

export interface Occluders {
  walls: Prism[];
  furniture: Prism[];
  ceilingM: number | null;
}

/** A surface the sensor may see: a map cell's centre at the height of what is there (floor or furniture top). */
export interface Cell {
  x: number;
  y: number;
  z: number;
}

const EPS = 1e-6;
/** A ray reaching a target counts as blocked only by what it enters before this fraction of the way. */
const REACHED = 1 - 1e-4;
/** Surface cells no finer than this (m), so a fine grid stays cheap [D]. */
export const MIN_CELL_M = 0.05;

const dot = (a: Vec3, b: Vec3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const tanHalf = (deg: number) => Math.tan((Math.min(deg / 2, 85) * Math.PI) / 180);

function piece(
  a: Vec2,
  u: Vec2,
  s0: number,
  s1: number,
  half: number,
  bottom: number,
  top: number,
): Prism {
  const m = (s0 + s1) / 2;
  return {
    centre: [a[0] + u[0] * m, a[1] + u[1] * m],
    half: [(s1 - s0) / 2, half],
    yaw: Math.atan2(u[1], u[0]),
    bottom,
    top,
  };
}

/** The map's walls (doorways the robot saw open cut out, above and below them kept) and its furniture, as prisms. */
export function occludersOf(map: SiteMap): Occluders {
  const walls: Prism[] = [];
  for (const w of map.walls) {
    const len = Math.hypot(w.b[0] - w.a[0], w.b[1] - w.a[1]);
    if (len < EPS) continue;
    const u: Vec2 = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
    const half = w.thicknessM / 2;
    const cuts = map.doors
      .filter((d) => d.state === 'Open' && d.opening.wallId === w.id)
      .map((d) => d.opening)
      .sort((p, q) => p.offsetM - q.offsetM);
    let s = 0;
    for (const o of cuts) {
      const s0 = Math.max(s, o.offsetM);
      const s1 = Math.min(len, o.offsetM + o.widthM);
      if (s0 > s) walls.push(piece(w.a, u, s, s0, half, 0, w.heightM));
      if (s1 > s0) {
        if (o.sillM > 0) walls.push(piece(w.a, u, s0, s1, half, 0, o.sillM));
        const lintel = o.sillM + o.heightM;
        if (lintel < w.heightM) walls.push(piece(w.a, u, s0, s1, half, lintel, w.heightM));
      }
      s = Math.max(s, s1);
    }
    if (s < len) walls.push(piece(w.a, u, s, len, half, 0, w.heightM));
  }
  const furniture = map.furniture.map(({ item }): Prism => ({
    centre: item.position,
    half: [item.sizeM[0] / 2, item.sizeM[1] / 2],
    yaw: item.yawRad,
    bottom: 0,
    top: item.sizeM[2],
  }));
  return { walls, furniture, ceilingM: map.ceilingHeightM };
}

/** Where the ray o + t·d is inside a prism, [enter, exit] in t, or null. */
export function prismSpan(o: Vec3, d: Vec3, p: Prism): [number, number] | null {
  const c = Math.cos(-p.yaw);
  const s = Math.sin(-p.yaw);
  const ox = o[0] - p.centre[0];
  const oy = o[1] - p.centre[1];
  const lo = [c * ox - s * oy, s * ox + c * oy, o[2]];
  const ld = [c * d[0] - s * d[1], s * d[0] + c * d[1], d[2]];
  const min = [-p.half[0], -p.half[1], p.bottom];
  const max = [p.half[0], p.half[1], p.top];
  let t0 = -Infinity;
  let t1 = Infinity;
  for (let k = 0; k < 3; k++) {
    const ok = lo[k] ?? 0;
    const dk = ld[k] ?? 0;
    const mn = min[k] ?? 0;
    const mx = max[k] ?? 0;
    if (Math.abs(dk) < 1e-12) {
      if (ok < mn || ok > mx) return null;
      continue;
    }
    const a = (mn - ok) / dk;
    const b = (mx - ok) / dk;
    t0 = Math.max(t0, Math.min(a, b));
    t1 = Math.min(t1, Math.max(a, b));
    if (t0 > t1) return null;
  }
  return [t0, t1];
}

/** How far behind the unit a wall it stands in is cut back to (m) [D]: so a ray back into the wall meets it. */
const WALL_GAP_M = 0.005;

/**
 * A wall whose plan footprint holds the mount (the robot measures walls to a
 * few centimetres, so a unit on a wall lands in it): the unit is on the face
 * toward the room it looks into, so the wall is kept behind it, cut back to
 * just behind the mount, and stops what goes back through it but not what
 * the unit looks out at. Null when the unit looks along the wall (no side
 * to keep) or stands at its far face.
 */
function behindMount(p: Prism, o: Vec3, facing: Vec3): Prism | null {
  const c = Math.cos(-p.yaw);
  const s = Math.sin(-p.yaw);
  const ly = s * (o[0] - p.centre[0]) + c * (o[1] - p.centre[1]);
  const fy = s * facing[0] + c * facing[1];
  if (Math.abs(fy) < 1e-3) return null;
  // The kept band across the wall, from its far face to just behind the mount.
  const [lo, hi] = fy > 0 ? [-p.half[1], ly - WALL_GAP_M] : [ly + WALL_GAP_M, p.half[1]];
  if (hi - lo <= EPS) return null;
  const mid = (lo + hi) / 2;
  // Back from the wall's local across-axis (y) to the plan.
  return {
    ...p,
    centre: [p.centre[0] - Math.sin(p.yaw) * mid, p.centre[1] + Math.cos(p.yaw) * mid],
    half: [p.half[0], (hi - lo) / 2],
  };
}

/**
 * What stands in the way of a sensor mounted at `o` looking along `facing`,
 * and the ceiling it hangs from.
 * - A wall the mount stands in is the wall the unit is on: kept behind it
 *   (`behindMount`), so it hides nothing the unit looks out at and still
 *   bounds the room. A piece of furniture the mount is inside is left out.
 * - A unit hangs below its ceiling: where the map's measured ceiling is lower
 *   than the mount, the ceiling is at the mount, and the walls that reached
 *   the measured ceiling (floor to ceiling) reach it too, so no ray passes
 *   over them into the next room.
 */
export function inTheWay(
  o: Vec3,
  facing: Vec3,
  occ: Occluders,
): { prisms: Prism[]; ceilingM: number | null } {
  const measured = occ.ceilingM;
  const ceilingM = measured === null ? null : Math.max(measured, o[2]);
  const underMount = (p: Prism) => prismSpan([o[0], o[1], p.bottom - 1], [0, 0, 1], p) !== null;
  const walls = occ.walls
    .flatMap((p) => {
      if (!underMount(p)) return [p];
      const kept = behindMount(p, o, facing);
      return kept ? [kept] : [];
    })
    .map((p) =>
      measured !== null && ceilingM !== null && p.top >= measured
        ? { ...p, top: Math.max(p.top, ceilingM) }
        : p,
    );
  const furniture = occ.furniture.filter((p) => {
    const span = prismSpan(o, [0, 0, 1], p);
    return !span || span[0] > 0 || span[1] < 0;
  });
  return { prisms: [...walls, ...furniture], ceilingM };
}

/** How far a unit ray from `o` goes before the floor, the ceiling, a prism or `range` stops it. */
export function firstHit(
  o: Vec3,
  d: Vec3,
  range: number,
  prisms: readonly Prism[],
  ceilingM: number | null,
): number {
  let t = range;
  if (d[2] < -EPS) t = Math.min(t, -o[2] / d[2]);
  if (ceilingM !== null && d[2] > EPS && o[2] <= ceilingM)
    t = Math.min(t, (ceilingM - o[2]) / d[2]);
  for (const p of prisms) {
    const span = prismSpan(o, d, p);
    if (span && span[0] > EPS && span[0] < t) t = span[0];
  }
  return t;
}

/** Whether the line from `o` reaches `target` with nothing in between. */
export function reaches(o: Vec3, target: Vec3, prisms: readonly Prism[]): boolean {
  const d: Vec3 = [target[0] - o[0], target[1] - o[1], target[2] - o[2]];
  return !prisms.some((p) => {
    const span = prismSpan(o, d, p);
    return span !== null && span[0] > EPS && span[0] < REACHED;
  });
}

/** Whether a direction is inside the field around the basis. */
export function inField(b: SensorBasis, field: Field, dir: Vec3): boolean {
  const along = dot(dir, b.forward);
  if (along <= EPS) return false;
  const x = dot(dir, b.right) / along;
  const y = dot(dir, b.up) / along;
  if (field.kind === 'Cone') return Math.hypot(x, y) <= tanHalf(field.hFovDeg) + EPS;
  if (field.kind === 'Frustum') {
    return (
      Math.abs(x) <= tanHalf(field.hFovDeg) + EPS && Math.abs(y) <= tanHalf(field.vFovDeg) + EPS
    );
  }
  return false;
}

/**
 * The map's known surfaces as cells: each cell the robot saw free (on the
 * floor) or covered by a piece of furniture (on its top), at the occupancy
 * grid's resolution or `MIN_CELL_M`, whichever is coarser.
 */
export function surfaceCells(map: SiteMap, occ: Occluders): { cells: Cell[]; step: number } {
  const g = decodeOccupancy(map.occupancy);
  const stride = Math.max(1, Math.ceil(MIN_CELL_M / g.res - 1e-9));
  const step = g.res * stride;
  const cells: Cell[] = [];
  for (let j = 0; j < g.h; j += stride) {
    for (let i = 0; i < g.w; i += stride) {
      const state = g.state[j * g.w + i];
      if (state === 0 || state === undefined) continue;
      const x = g.origin[0] + (i + stride / 2) * g.res;
      const y = g.origin[1] + (j + stride / 2) * g.res;
      let z = -1;
      for (const p of occ.furniture) {
        const span = prismSpan([x, y, -1], [0, 0, 1], p);
        if (span) z = Math.max(z, p.top);
      }
      if (z < 0 && state !== 1) continue;
      cells.push({ x, y, z: Math.max(0, z) });
    }
  }
  return { cells, step };
}

/** The surface cells inside the field and its range: those it sees, and those something hides. */
export function footprint(
  mount: Vec3,
  b: SensorBasis,
  field: Field,
  occ: Occluders,
  cells: readonly Cell[],
): { seen: Cell[]; hidden: Cell[] } {
  const { prisms } = inTheWay(mount, b.forward, occ);
  const seen: Cell[] = [];
  const hidden: Cell[] = [];
  for (const c of cells) {
    const d: Vec3 = [c.x - mount[0], c.y - mount[1], c.z - mount[2]];
    const dist = Math.hypot(d[0], d[1], d[2]);
    if (dist > field.rangeM || !inField(b, field, d)) continue;
    (reaches(mount, [c.x, c.y, c.z], prisms) ? seen : hidden).push(c);
  }
  return { seen, hidden };
}

/**
 * The outline of a set of cells: each side of a cell with no cell of the set
 * beside it, as segments [x0, y0, z, x1, y1, z] at the cell's surface height,
 * so the edge of what a sensor sees reads apart from its volume.
 */
export function cellOutline(cells: readonly Cell[], step: number): number[] {
  const first = cells[0];
  if (!first) return [];
  const key = (i: number, j: number) => `${i},${j}`;
  const index = (c: Cell): [number, number] => [
    Math.round((c.x - first.x) / step),
    Math.round((c.y - first.y) / step),
  ];
  const have = new Set(cells.map((c) => key(...index(c))));
  const h = step / 2;
  const out: number[] = [];
  for (const c of cells) {
    const [i, j] = index(c);
    if (!have.has(key(i, j - 1))) out.push(c.x - h, c.y - h, c.z, c.x + h, c.y - h, c.z);
    if (!have.has(key(i + 1, j))) out.push(c.x + h, c.y - h, c.z, c.x + h, c.y + h, c.z);
    if (!have.has(key(i, j + 1))) out.push(c.x + h, c.y + h, c.z, c.x - h, c.y + h, c.z);
    if (!have.has(key(i - 1, j))) out.push(c.x - h, c.y + h, c.z, c.x - h, c.y - h, c.z);
  }
  return out;
}

/** Unit directions across the field: rows × columns of a rectangle (frustum) or rings × spokes (cone). */
function fieldRays(b: SensorBasis, field: Field, n: number): { grid: Vec3[][]; wrap: boolean } {
  const ray = (x: number, y: number): Vec3 =>
    norm([
      b.forward[0] + b.right[0] * x + b.up[0] * y,
      b.forward[1] + b.right[1] * x + b.up[1] * y,
      b.forward[2] + b.right[2] * x + b.up[2] * y,
    ]);
  const grid: Vec3[][] = [];
  if (field.kind === 'Cone') {
    const r = tanHalf(field.hFovDeg);
    for (let i = 1; i <= n; i++) {
      const row: Vec3[] = [];
      for (let k = 0; k < n; k++) {
        const th = (2 * Math.PI * k) / n;
        row.push(ray((r * i * Math.cos(th)) / n, (r * i * Math.sin(th)) / n));
      }
      grid.push(row);
    }
    return { grid, wrap: true };
  }
  const tx = tanHalf(field.hFovDeg);
  const ty = tanHalf(field.vFovDeg);
  for (let i = 0; i < n; i++) {
    const row: Vec3[] = [];
    for (let k = 0; k < n; k++)
      row.push(ray(tx * (2 * (k / (n - 1)) - 1), ty * (2 * (i / (n - 1)) - 1)));
    grid.push(row);
  }
  return { grid, wrap: false };
}

/**
 * The field as a volume cut at the first thing each ray meets: the far
 * surface over an n × n grid of rays and the sides from the lens to the rim,
 * as triangles in the sensor's local frame scaled 0..1 along the axis (the
 * beam shader's frame, frustumGeometry `toLocal`). Null for a field kind with
 * no volume here (the robot's LiDAR plane).
 */
export function coverageVolume(
  mount: Vec3,
  b: SensorBasis,
  field: Field,
  occ: Occluders,
  n = 24,
): { positions: Float32Array; length: number } | null {
  if (field.kind !== 'Frustum' && field.kind !== 'Cone') return null;
  const { prisms, ceilingM } = inTheWay(mount, b.forward, occ);
  const { grid, wrap } = fieldRays(b, field, n);
  const hit = grid.map((row) =>
    row.map((d): Vec3 => {
      const t = firstHit(mount, d, field.rangeM, prisms, ceilingM);
      return [mount[0] + d[0] * t, mount[1] + d[1] * t, mount[2] + d[2] * t];
    }),
  );
  const tris: Vec3[] = [];
  const cols = wrap ? n : n - 1;
  for (let i = 0; i + 1 < hit.length; i++) {
    const r0 = hit[i] ?? [];
    const r1 = hit[i + 1] ?? [];
    for (let k = 0; k < cols; k++) {
      const k1 = (k + 1) % n;
      const a = r0[k];
      const bb = r0[k1];
      const c = r1[k1];
      const d = r1[k];
      if (a && bb && c && d) tris.push(a, bb, c, a, c, d);
    }
  }
  // The rim: a cone's outer ring; a frustum's four edges, in order round the frame.
  const rim: Vec3[] = [];
  const last = hit.length - 1;
  if (wrap) rim.push(...(hit[last] ?? []));
  else {
    for (let k = 0; k < n; k++) rim.push(hit[0]?.[k] ?? mount);
    for (let i = 1; i < n; i++) rim.push(hit[i]?.[n - 1] ?? mount);
    for (let k = n - 2; k >= 0; k--) rim.push(hit[last]?.[k] ?? mount);
    for (let i = n - 2; i > 0; i--) rim.push(hit[i]?.[0] ?? mount);
  }
  rim.forEach((p, k) => tris.push(mount, p, rim[(k + 1) % rim.length] ?? p));
  const { local, length } = toLocal(mount, b, tris);
  const positions = new Float32Array(local.length * 3);
  local.forEach((p, i) => positions.set([p[0] / length, p[1] / length, p[2] / length], i * 3));
  return { positions, length };
}
