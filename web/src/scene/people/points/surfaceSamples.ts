/**
 * Points on a skinned body's surface, for drawing the person as a point
 * cloud that the GPU skins with the person's own bones.
 *
 * Samples are drawn uniformly by area over every triangle of the given
 * surfaces (body, clothes, shoes, hair), each sample independent, so any
 * prefix of the result is itself a uniform sample: a far figure draws only
 * the first n points. A surface may reject samples by texture coordinate
 * (alpha-tested hair cards keep only their opaque texels), which keeps the
 * distribution uniform over what is actually visible.
 *
 * A sample's skin weights are the barycentric blend of its triangle's three
 * vertex weight sets, bone by bone, reduced to the four largest and
 * renormalised (the GPU skins four influences per vertex, as the meshes do).
 *
 * Pure: plain arrays in, typed arrays out; no three.js objects.
 */
import { seededRandom } from '@/lib/random';

/** One skinned surface, in its own bind space. */
export interface SourceSurface {
  /** xyz per vertex. */
  positions: ArrayLike<number>;
  /** xyz per vertex (unit). */
  normals: ArrayLike<number>;
  /** uv per vertex, or null when no surface test needs them. */
  uvs: ArrayLike<number> | null;
  /** Four bone indices per vertex, in this surface's skeleton. */
  skinIndex: ArrayLike<number>;
  /** Four weights per vertex. */
  skinWeight: ArrayLike<number>;
  /** Three vertex indices per triangle; null for a non-indexed triangle list. */
  index: ArrayLike<number> | null;
  /**
   * Column-major 4×4 from this surface's bind space into the target's (the
   * mesh the points are bound with), or null when they are the same space.
   */
  toTarget: ArrayLike<number> | null;
  /** This surface's bone index → the target skeleton's bone index, or null for the same order. */
  boneRemap: ArrayLike<number> | null;
  /** Keep a sample at texture coordinate (u, v)? Null keeps every sample. */
  keep: ((u: number, v: number) => boolean) | null;
}

export interface SurfaceSamples {
  count: number;
  /**
   * Total area sampled (before any rejection), in the target space's units squared: m² only
   * where that space is metric. The packed humans' bind space is quantized (about 0.1 mm a
   * unit); bodyPointsBuild scales by its bindUnitM².
   */
  areaM2: number;
  /** Fraction of the area the keep tests accepted (1 without tests). */
  keptFraction: number;
  position: Float32Array;
  normal: Float32Array;
  skinIndex: Uint16Array;
  skinWeight: Float32Array;
  /** A uniform [0, 1) value per point (size and shimmer variation). */
  seed: Float32Array;
}

/** Attempts per sample before a rejecting surface counts as fully transparent [D]. */
const MAX_ATTEMPTS = 64;

function triangleCount(s: SourceSurface): number {
  return s.index ? Math.floor(s.index.length / 3) : Math.floor(s.positions.length / 9);
}

function vertexOf(s: SourceSurface, tri: number, corner: number): number {
  const k = tri * 3 + corner;
  return s.index ? (s.index[k] ?? 0) : k;
}

function at(a: ArrayLike<number>, i: number): number {
  return a[i] ?? 0;
}

function triangleArea(s: SourceSurface, tri: number): number {
  const p = s.positions;
  const a = vertexOf(s, tri, 0) * 3;
  const b = vertexOf(s, tri, 1) * 3;
  const c = vertexOf(s, tri, 2) * 3;
  const ux = at(p, b) - at(p, a);
  const uy = at(p, b + 1) - at(p, a + 1);
  const uz = at(p, b + 2) - at(p, a + 2);
  const vx = at(p, c) - at(p, a);
  const vy = at(p, c + 1) - at(p, a + 1);
  const vz = at(p, c + 2) - at(p, a + 2);
  const cx = uy * vz - uz * vy;
  const cy = uz * vx - ux * vz;
  const cz = ux * vy - uy * vx;
  return 0.5 * Math.sqrt(cx * cx + cy * cy + cz * cz);
}

/** Index of the first cumulative value greater than x (binary search). */
function pick(cumulative: Float64Array, x: number): number {
  let lo = 0;
  let hi = cumulative.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if ((cumulative[mid] ?? 0) > x) hi = mid;
    else lo = mid + 1;
  }
  return lo;
}

function transformPoint(m: ArrayLike<number>, x: number, y: number, z: number, out: number[]) {
  out[0] = at(m, 0) * x + at(m, 4) * y + at(m, 8) * z + at(m, 12);
  out[1] = at(m, 1) * x + at(m, 5) * y + at(m, 9) * z + at(m, 13);
  out[2] = at(m, 2) * x + at(m, 6) * y + at(m, 10) * z + at(m, 14);
}

function transformDirection(m: ArrayLike<number>, x: number, y: number, z: number, out: number[]) {
  out[0] = at(m, 0) * x + at(m, 4) * y + at(m, 8) * z;
  out[1] = at(m, 1) * x + at(m, 5) * y + at(m, 9) * z;
  out[2] = at(m, 2) * x + at(m, 6) * y + at(m, 10) * z;
}

/**
 * Blend three vertices' four-bone weight sets with barycentric factors and
 * keep the four largest influences, renormalised. Writes 4 indices and 4
 * weights at `o` in the outputs. Exported for tests.
 */
export function blendSkin(
  bones: readonly number[],
  weights: readonly number[],
  outIndex: Uint16Array,
  outWeight: Float32Array,
  o: number,
): void {
  // Merge duplicates (at most 12 entries), then select the top four.
  const ids: number[] = [];
  const ws: number[] = [];
  for (let i = 0; i < bones.length; i += 1) {
    const w = weights[i] ?? 0;
    if (w <= 0) continue;
    const b = bones[i] ?? 0;
    const j = ids.indexOf(b);
    if (j >= 0) ws[j] = (ws[j] ?? 0) + w;
    else {
      ids.push(b);
      ws.push(w);
    }
  }
  let total = 0;
  for (let slot = 0; slot < 4; slot += 1) {
    let best = -1;
    for (let j = 0; j < ids.length; j += 1)
      if ((ws[j] ?? 0) > 0 && (best < 0 || (ws[j] ?? 0) > (ws[best] ?? 0))) best = j;
    if (best < 0) {
      outIndex[o + slot] = 0;
      outWeight[o + slot] = 0;
      continue;
    }
    outIndex[o + slot] = ids[best] ?? 0;
    outWeight[o + slot] = ws[best] ?? 0;
    total += ws[best] ?? 0;
    ws[best] = 0;
  }
  if (total > 0)
    for (let slot = 0; slot < 4; slot += 1)
      outWeight[o + slot] = (outWeight[o + slot] ?? 0) / total;
}

/** `count` uniform surface samples over all `surfaces`, reproducible for a given seed. */
export function sampleSurfaces(
  surfaces: readonly SourceSurface[],
  count: number,
  seed: number,
): SurfaceSamples {
  const tris: { surface: number; tri: number }[] = [];
  const areas: number[] = [];
  surfaces.forEach((s, si) => {
    const n = triangleCount(s);
    for (let t = 0; t < n; t += 1) {
      const a = triangleArea(s, t);
      if (a > 0) {
        tris.push({ surface: si, tri: t });
        areas.push(a);
      }
    }
  });
  if (tris.length === 0) throw new Error('surface samples: no triangles with area');
  const cumulative = new Float64Array(areas.length);
  let areaM2 = 0;
  areas.forEach((a, i) => {
    areaM2 += a;
    cumulative[i] = areaM2;
  });

  const random = seededRandom(seed);
  const position = new Float32Array(count * 3);
  const normal = new Float32Array(count * 3);
  const skinIndex = new Uint16Array(count * 4);
  const skinWeight = new Float32Array(count * 4);
  const seeds = new Float32Array(count);
  const p = [0, 0, 0];
  const n = [0, 0, 0];
  const bones: number[] = new Array<number>(12).fill(0);
  const weights: number[] = new Array<number>(12).fill(0);
  let attempts = 0;
  let accepted = 0;

  for (let i = 0; i < count; i += 1) {
    let placed = false;
    for (let attempt = 0; attempt < MAX_ATTEMPTS && !placed; attempt += 1) {
      attempts += 1;
      const entry = tris[pick(cumulative, random() * areaM2)];
      if (!entry) continue;
      const s = surfaces[entry.surface];
      if (!s) continue;
      const r1 = Math.sqrt(random());
      const r2 = random();
      const l0 = 1 - r1;
      const l1 = r1 * (1 - r2);
      const l2 = r1 * r2;
      const v0 = vertexOf(s, entry.tri, 0);
      const v1 = vertexOf(s, entry.tri, 1);
      const v2 = vertexOf(s, entry.tri, 2);
      if (s.keep && s.uvs) {
        const u = l0 * at(s.uvs, v0 * 2) + l1 * at(s.uvs, v1 * 2) + l2 * at(s.uvs, v2 * 2);
        const v =
          l0 * at(s.uvs, v0 * 2 + 1) + l1 * at(s.uvs, v1 * 2 + 1) + l2 * at(s.uvs, v2 * 2 + 1);
        if (!s.keep(u, v)) continue;
      }
      accepted += 1;
      placed = true;
      const P = s.positions;
      const N = s.normals;
      const x = l0 * at(P, v0 * 3) + l1 * at(P, v1 * 3) + l2 * at(P, v2 * 3);
      const y = l0 * at(P, v0 * 3 + 1) + l1 * at(P, v1 * 3 + 1) + l2 * at(P, v2 * 3 + 1);
      const z = l0 * at(P, v0 * 3 + 2) + l1 * at(P, v1 * 3 + 2) + l2 * at(P, v2 * 3 + 2);
      const nx = l0 * at(N, v0 * 3) + l1 * at(N, v1 * 3) + l2 * at(N, v2 * 3);
      const ny = l0 * at(N, v0 * 3 + 1) + l1 * at(N, v1 * 3 + 1) + l2 * at(N, v2 * 3 + 1);
      const nz = l0 * at(N, v0 * 3 + 2) + l1 * at(N, v1 * 3 + 2) + l2 * at(N, v2 * 3 + 2);
      if (s.toTarget) {
        transformPoint(s.toTarget, x, y, z, p);
        transformDirection(s.toTarget, nx, ny, nz, n);
      } else {
        p[0] = x;
        p[1] = y;
        p[2] = z;
        n[0] = nx;
        n[1] = ny;
        n[2] = nz;
      }
      const len = Math.hypot(n[0] ?? 0, n[1] ?? 0, n[2] ?? 0) || 1;
      position.set(p, i * 3);
      normal[i * 3] = (n[0] ?? 0) / len;
      normal[i * 3 + 1] = (n[1] ?? 0) / len;
      normal[i * 3 + 2] = (n[2] ?? 1) / len;
      const lambdas = [l0, l1, l2];
      const verts = [v0, v1, v2];
      for (let c = 0; c < 3; c += 1) {
        const vtx = verts[c] ?? 0;
        for (let k = 0; k < 4; k += 1) {
          const raw = at(s.skinIndex, vtx * 4 + k);
          bones[c * 4 + k] = s.boneRemap ? at(s.boneRemap, raw) : raw;
          weights[c * 4 + k] = (lambdas[c] ?? 0) * at(s.skinWeight, vtx * 4 + k);
        }
      }
      blendSkin(bones, weights, skinIndex, skinWeight, i * 4);
      seeds[i] = random();
    }
    if (!placed) throw new Error('surface samples: the keep tests reject every sample');
  }
  return {
    count,
    areaM2,
    keptFraction: attempts > 0 ? accepted / attempts : 1,
    position,
    normal,
    skinIndex,
    skinWeight,
    seed: seeds,
  };
}
