/**
 * The duvet over a bed: the website's copy of vigil-body `duvet` (Rust),
 * step for step, so the page draws the surface the IR camera, the depth
 * sensors and the radar see. tools/bodyPoseCheck.test.mjs drapes the
 * three.js-skinned bodies of bodyPose.fixture.json with this and compares
 * the heights with vigil-body's.
 *
 * A heightfield over the bed: the higher of the duvet lying flat on the
 * mattress and the duvet resting on the body (its top plus the loft,
 * falling away beside it at the drape slope), hanging over the mattress's
 * sides, smoothed, and kept off the skin. Breathing: base + c·fieldChest +
 * a·fieldAbdomen (heights per metre of excursion), exactly linear.
 */
import type { DuvetCover, PersonState } from '@/data/contract';

/** vigil-body duvet constants (see duvet.rs for their sources and [D] tags). */
export const WIDTH_M = 1.35;
export const LENGTH_M = 2.0;
export const GRID_M = 0.02;
export const LOFT_M = 0.03;
const DRAPE_SLOPE = 1.0;
const SKIRT_M = 0.25;
const SKIRT_SLOPE = 3.0;
const CLEAR_M = 0.005;
export const PROBE_M = 0.01;
const FOLDED_LOFT = 2.0;
const SHOULDER_TUCK_M = 0.03;

/** The mattress: footprint centre and yaw (headboard at local −x), size, top height. */
export interface Bed {
  center: readonly [number, number];
  yawRad: number;
  lengthM: number;
  widthM: number;
  topM: number;
}

/** Bed-frame (u along from the head end, v across) of a simulator (x, y). */
export function bedLocal(bed: Bed, x: number, y: number): [number, number] {
  const s = Math.sin(bed.yawRad);
  const c = Math.cos(bed.yawRad);
  const dx = x - bed.center[0];
  const dy = y - bed.center[1];
  return [c * dx + s * dy + bed.lengthM / 2, -s * dx + c * dy];
}

/** Simulator (x, y) of a bed-frame point. */
export function bedWorld(bed: Bed, u: number, v: number): [number, number] {
  const s = Math.sin(bed.yawRad);
  const c = Math.cos(bed.yawRad);
  const lx = u - bed.lengthM / 2;
  return [bed.center[0] + c * lx - s * v, bed.center[1] + s * lx + c * v];
}

/** vigil-body duvet::cover_of: `Auto` follows the state. */
export function coverOf(state: PersonState, duvet: DuvetCover | undefined): DuvetCover {
  if (duvet && duvet !== 'Auto') return duvet;
  if (state === 'LyingInBed') return 'Shoulders';
  if (state === 'SittingInBed') return 'Hips';
  return 'Off';
}

/** The duvet's grid: `nu` nodes along from `u0`, `nv` across; node (i, j) is index i·nv + j. */
export interface Grid {
  u0: number;
  nu: number;
  nv: number;
}

function grid(u0: number, bed: Bed): Grid {
  const nu = Math.max(Math.round((bed.lengthM - u0) / GRID_M), 1) + 1;
  const nv = Math.round(WIDTH_M / GRID_M) + 1;
  return { u0, nu, nv };
}

function cellOf(g: Grid, u: number, v: number): number {
  const i = Math.round((u - g.u0) / GRID_M);
  const j = Math.round((v + WIDTH_M / 2) / GRID_M);
  return i >= 0 && j >= 0 && i < g.nu && j < g.nv ? i * g.nv + j : -1;
}

/** Simulator-frame skin positions (x, y, z) of a posed body's opaque parts, flat. */
export type SkinPoints = Float32Array | readonly number[];

/** Per skin point its grid cell in the rest pose (−1 outside). */
function cells(g: Grid, bed: Bed, rest: SkinPoints): Int32Array {
  const out = new Int32Array(rest.length / 3);
  for (let k = 0; k < out.length; k++) {
    const [u, v] = bedLocal(bed, (rest[3 * k] ?? 0), (rest[3 * k + 1] ?? 0));
    out[k] = cellOf(g, u, v);
  }
  return out;
}

function raster(g: Grid, at: Int32Array, pts: SkinPoints): Float64Array {
  const h = new Float64Array(g.nu * g.nv).fill(Number.NEGATIVE_INFINITY);
  for (let k = 0; k < at.length; k++) {
    const cell = (at[k] ?? Number.NEGATIVE_INFINITY);
    if (cell >= 0) h[cell] = Math.max((h[cell] ?? Number.NEGATIVE_INFINITY), (pts[3 * k + 2] ?? 0));
  }
  return h;
}

/** vigil-body duvet::heights, the same passes in the same order. */
function heights(g: Grid, bed: Bed, body: Float64Array | null, loft: number): Float64Array {
  const { nu, nv } = g;
  const at = (i: number, j: number) => i * nv + j;
  const f32 = Math.fround;
  const h = new Float64Array(nu * nv);
  for (let k = 0; k < h.length; k++) h[k] = body ? f32((body[k] ?? Number.NEGATIVE_INFINITY) + loft) : Number.NEGATIVE_INFINITY;
  const d1 = f32(DRAPE_SLOPE * GRID_M);
  const d2 = f32(f32(DRAPE_SLOPE * GRID_M) * f32(Math.SQRT2));
  for (let i = 0; i < nu; i++) {
    for (let j = 0; j < nv; j++) {
      let best = (h[at(i, j)] ?? Number.NEGATIVE_INFINITY);
      if (i > 0) {
        best = Math.max(best, f32((h[at(i - 1, j)] ?? Number.NEGATIVE_INFINITY) - d1));
        if (j > 0) best = Math.max(best, f32((h[at(i - 1, j - 1)] ?? Number.NEGATIVE_INFINITY) - d2));
        if (j + 1 < nv) best = Math.max(best, f32((h[at(i - 1, j + 1)] ?? Number.NEGATIVE_INFINITY) - d2));
      }
      if (j > 0) best = Math.max(best, f32((h[at(i, j - 1)] ?? Number.NEGATIVE_INFINITY) - d1));
      h[at(i, j)] = best;
    }
  }
  for (let i = nu - 1; i >= 0; i--) {
    for (let j = nv - 1; j >= 0; j--) {
      let best = (h[at(i, j)] ?? Number.NEGATIVE_INFINITY);
      if (i + 1 < nu) {
        best = Math.max(best, f32((h[at(i + 1, j)] ?? Number.NEGATIVE_INFINITY) - d1));
        if (j > 0) best = Math.max(best, f32((h[at(i + 1, j - 1)] ?? Number.NEGATIVE_INFINITY) - d2));
        if (j + 1 < nv) best = Math.max(best, f32((h[at(i + 1, j + 1)] ?? Number.NEGATIVE_INFINITY) - d2));
      }
      if (j + 1 < nv) best = Math.max(best, f32((h[at(i, j + 1)] ?? Number.NEGATIVE_INFINITY) - d1));
      h[at(i, j)] = best;
    }
  }
  const flat = f32(bed.topM + loft);
  for (let i = 0; i < nu; i++) {
    for (let j = 0; j < nv; j++) {
      const v = -WIDTH_M / 2 + j * GRID_M;
      const out = Math.abs(v) - bed.widthM / 2;
      let z = Math.max((h[at(i, j)] ?? Number.NEGATIVE_INFINITY), flat);
      if (out > 0) z = Math.max(Math.min(z, f32(flat - SKIRT_SLOPE * out)), f32(bed.topM - SKIRT_M));
      h[at(i, j)] = z;
    }
  }
  for (let pass = 0; pass < 2; pass++) {
    const src = h.slice();
    for (let i = 0; i < nu; i++) {
      for (let j = 0; j < nv; j++) {
        let sum = 0;
        let n = 0;
        for (let di = Math.max(i - 1, 0); di <= Math.min(i + 1, nu - 1); di++) {
          for (let dj = Math.max(j - 1, 0); dj <= Math.min(j + 1, nv - 1); dj++) {
            sum += (src[at(di, dj)] ?? Number.NEGATIVE_INFINITY);
            n += 1;
          }
        }
        h[at(i, j)] = f32(sum / n);
      }
    }
  }
  if (body) {
    const keep = Math.max(0.5 * loft, CLEAR_M);
    for (let k = 0; k < h.length; k++) h[k] = Math.max((h[k] ?? Number.NEGATIVE_INFINITY), f32((body[k] ?? Number.NEGATIVE_INFINITY) + keep));
  }
  return h;
}

/** A posed body for the drape: its opaque skin points and its shoulder and hip joints. */
export interface DrapeBody {
  skin: SkinPoints;
  /** Simulator (x, y) of the shoulder and hip joints (vigil-body keypoints 2, 3, 8, 9). */
  shoulders: readonly [readonly [number, number], readonly [number, number]];
  hips: readonly [readonly [number, number], readonly [number, number]];
}

/** The drape: the grid, base heights and the heights per metre of each excursion. */
export interface DuvetDrape {
  bed: Bed;
  grid: Grid;
  heights: Float64Array;
  fieldChest: Float64Array;
  fieldAbdomen: Float64Array;
}

/**
 * vigil-body duvet::drape. `bodyAt(chest, abdomen)` poses the sleeper at
 * those excursions (support lift included), or the bed is empty (`null`).
 */
export function drapeDuvet(bed: Bed, cover: DuvetCover, bodyAt: ((chestM: number, abdomenM: number) => DrapeBody) | null): DuvetDrape {
  const rest = bodyAt ? bodyAt(0, 0) : null;
  const along = (p: readonly [number, number]) => bedLocal(bed, p[0], p[1])[0];
  let u0: number;
  let loft = LOFT_M;
  const restsOnBody = rest !== null;
  if (cover === 'Shoulders' && rest) {
    u0 = Math.min(along(rest.shoulders[0]), along(rest.shoulders[1])) - SHOULDER_TUCK_M;
  } else if (cover === 'Hips' && rest) {
    u0 = Math.min(along(rest.hips[0]), along(rest.hips[1]));
  } else if (cover === 'PushedDown') {
    u0 = (bed.lengthM * 2) / 3;
    loft = LOFT_M * FOLDED_LOFT;
  } else {
    u0 = bed.lengthM / 2;
    loft = LOFT_M * FOLDED_LOFT;
  }
  u0 = Math.min(Math.max(Math.fround(u0), bed.lengthM - LENGTH_M), bed.lengthM - 2 * GRID_M);
  const g = grid(u0, bed);
  const bins = rest ? cells(g, bed, rest.skin) : new Int32Array(0);
  const surface = (b: DrapeBody | null) => heights(g, bed, b && restsOnBody ? raster(g, bins, b.skin) : null, loft);
  const h0 = surface(rest);
  const probe = (c: number, a: number) => {
    const out = new Float64Array(h0.length);
    if (!bodyAt) return out;
    const h = surface(bodyAt(c, a));
    for (let k = 0; k < h.length; k++) out[k] = ((h[k] ?? Number.NEGATIVE_INFINITY) - (h0[k] ?? Number.NEGATIVE_INFINITY)) / PROBE_M;
    return out;
  };
  return { bed, grid: g, heights: h0, fieldChest: probe(PROBE_M, 0), fieldAbdomen: probe(0, PROBE_M) };
}
