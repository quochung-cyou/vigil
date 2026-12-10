/**
 * Verification run two ways, nothing in the app imports it: in node by
 * pointsOnFigures.test.ts (the gate's web tests; the published files with
 * their textures left out) and in a browser page by tools/points_check.mjs
 * (through the Vite dev server, textures and all). Do the point-cloud body
 * and the skeleton land on the posed mesh?
 *
 * For a character file set (one level, or all three as the wing carries
 * them) it builds the rig exactly as the site does (buildHumanRig), places
 * and turns it, plays a clip, attaches the points (attachFigurePoints) and
 * skins everything on the CPU with three.js's own applyBoneTransform — the
 * same maths as the GPU. It then measures how far each body point is from
 * the nearest vertex of the posed mesh, and each skeleton joint from the
 * bone it marks. A second rig of the same character, in another pose,
 * shares the sampled buffers, so a sharing mistake shows up too.
 */
import { type BufferAttribute, Group, Matrix4, Vector3, type SkinnedMesh } from 'three';
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js';
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js';
import { buildHumanRig, type LoadedLod } from '@/scene/people/human/humanAssets';
import type { ClipName } from '@/scene/people/human/humanRig';
import {
  CHARACTER_IDS,
  LODS,
  type CharacterId,
  type Lod,
} from '@/scene/people/human/humanManifest';
import { attachFigurePoints, type FigurePoints } from './bodyPointsBuild';
import { createBodyPointsMaterial, createSkeletonMaterial } from './bodyPointsMaterial';

export interface FigureCheck {
  rig: string;
  clip: string;
  points: number;
  /** Distance from a body point to the posed mesh surface (nearest triangle), m. */
  meanM: number;
  p99M: number;
  maxM: number;
  /** Largest distance from a skeleton joint dot to its bone's posed origin, m. */
  jointMaxM: number;
  /** Dots of the skeleton overlay (joints and bone lines). */
  skeletonDots: number;
  /** Median gap between neighbouring dots along the bones, posed, m (BONE_DOT_SPACING_M). */
  boneDotGapM: number;
  /** Body dot diameter at the finest level, m (PointLevel.sizeM: what the shader draws). */
  dotSizeM: number;
}

const CELL_M = 0.05;
/** Search radius in cells; a point farther than this from every vertex reports SEARCH_CAP_M. */
const SEARCH_RINGS = 4;
export const SEARCH_CAP_M = SEARCH_RINGS * CELL_M;

function key(x: number, y: number, z: number): string {
  return `${Math.floor(x / CELL_M)},${Math.floor(y / CELL_M)},${Math.floor(z / CELL_M)}`;
}

/** World positions of a skinned object's vertices (CPU skinning, as the GPU does). */
function skinned(o: SkinnedMesh, count?: number): Float32Array {
  const pos = o.geometry.getAttribute('position') as BufferAttribute;
  const n = Math.min(count ?? pos.count, pos.count);
  const out = new Float32Array(n * 3);
  const v = new Vector3();
  for (let i = 0; i < n; i += 1) {
    v.fromBufferAttribute(pos, i);
    o.applyBoneTransform(i, v);
    v.applyMatrix4(o.matrixWorld);
    out[i * 3] = v.x;
    out[i * 3 + 1] = v.y;
    out[i * 3 + 2] = v.z;
  }
  return out;
}

/** A posed triangle soup: 9 numbers per triangle. */
function skinnedTriangles(m: SkinnedMesh): Float32Array {
  const verts = skinned(m);
  const index = m.geometry.index;
  const n = index ? index.count : verts.length / 3;
  const out = new Float32Array(n * 3);
  for (let k = 0; k < n; k += 1) {
    const v = index ? index.getX(k) : k;
    out[k * 3] = verts[v * 3] ?? 0;
    out[k * 3 + 1] = verts[v * 3 + 1] ?? 0;
    out[k * 3 + 2] = verts[v * 3 + 2] ?? 0;
  }
  return out;
}

const _a = new Vector3();
const _b = new Vector3();
const _c = new Vector3();
const _p = new Vector3();
const _ab = new Vector3();
const _ac = new Vector3();
const _ap = new Vector3();
const _bp = new Vector3();
const _cp = new Vector3();
const _q = new Vector3();

/** Distance from p to triangle abc (closest point by Voronoi region, Ericson §5.1.5). */
function pointTriangle(p: Vector3, a: Vector3, b: Vector3, c: Vector3): number {
  _ab.subVectors(b, a);
  _ac.subVectors(c, a);
  _ap.subVectors(p, a);
  const d1 = _ab.dot(_ap);
  const d2 = _ac.dot(_ap);
  if (d1 <= 0 && d2 <= 0) return p.distanceTo(a);
  _bp.subVectors(p, b);
  const d3 = _ab.dot(_bp);
  const d4 = _ac.dot(_bp);
  if (d3 >= 0 && d4 <= d3) return p.distanceTo(b);
  const vc = d1 * d4 - d3 * d2;
  if (vc <= 0 && d1 >= 0 && d3 <= 0)
    return p.distanceTo(_q.copy(a).addScaledVector(_ab, d1 / (d1 - d3)));
  _cp.subVectors(p, c);
  const d5 = _ab.dot(_cp);
  const d6 = _ac.dot(_cp);
  if (d6 >= 0 && d5 <= d6) return p.distanceTo(c);
  const vb = d5 * d2 - d1 * d6;
  if (vb <= 0 && d2 >= 0 && d6 <= 0)
    return p.distanceTo(_q.copy(a).addScaledVector(_ac, d2 / (d2 - d6)));
  const va = d3 * d6 - d5 * d4;
  if (va <= 0 && d4 - d3 >= 0 && d5 - d6 >= 0) {
    const w = (d4 - d3) / (d4 - d3 + (d5 - d6));
    _bp.subVectors(c, b);
    return p.distanceTo(_q.copy(b).addScaledVector(_bp, w));
  }
  const denom = 1 / (va + vb + vc);
  const v = vb * denom;
  const w = vc * denom;
  return p.distanceTo(_q.copy(a).addScaledVector(_ab, v).addScaledVector(_ac, w));
}

/** Distance from each point to the nearest posed triangle (capped at SEARCH_CAP_M). */
function surfaceDistances(points: Float32Array, tris: Float32Array): Float64Array {
  const grid = new Map<string, number[]>();
  const triCount = tris.length / 9;
  for (let t = 0; t < triCount; t += 1) {
    let x0 = Infinity;
    let y0 = Infinity;
    let z0 = Infinity;
    let x1 = -Infinity;
    let y1 = -Infinity;
    let z1 = -Infinity;
    for (let k = 0; k < 3; k += 1) {
      const x = tris[t * 9 + k * 3] ?? 0;
      const y = tris[t * 9 + k * 3 + 1] ?? 0;
      const z = tris[t * 9 + k * 3 + 2] ?? 0;
      x0 = Math.min(x0, x);
      y0 = Math.min(y0, y);
      z0 = Math.min(z0, z);
      x1 = Math.max(x1, x);
      y1 = Math.max(y1, y);
      z1 = Math.max(z1, z);
    }
    // Every cell the triangle's box touches.
    for (let gx = Math.floor(x0 / CELL_M); gx <= Math.floor(x1 / CELL_M); gx += 1)
      for (let gy = Math.floor(y0 / CELL_M); gy <= Math.floor(y1 / CELL_M); gy += 1)
        for (let gz = Math.floor(z0 / CELL_M); gz <= Math.floor(z1 / CELL_M); gz += 1) {
          const k = `${gx},${gy},${gz}`;
          const list = grid.get(k) ?? [];
          list.push(t);
          grid.set(k, list);
        }
  }
  const out = new Float64Array(points.length / 3);
  for (let i = 0; i < out.length; i += 1) {
    _p.set(points[i * 3] ?? 0, points[i * 3 + 1] ?? 0, points[i * 3 + 2] ?? 0);
    let best = Infinity;
    for (let r = 0; r <= SEARCH_RINGS && best > Math.max(0, r - 1) * CELL_M; r += 1) {
      for (let dx = -r; dx <= r; dx += 1)
        for (let dy = -r; dy <= r; dy += 1)
          for (let dz = -r; dz <= r; dz += 1) {
            if (Math.max(Math.abs(dx), Math.abs(dy), Math.abs(dz)) !== r) continue;
            const list = grid.get(key(_p.x + dx * CELL_M, _p.y + dy * CELL_M, _p.z + dz * CELL_M));
            if (!list) continue;
            for (const t of list) {
              _a.fromArray(tris, t * 9);
              _b.fromArray(tris, t * 9 + 3);
              _c.fromArray(tris, t * 9 + 6);
              const d = pointTriangle(_p, _a, _b, _c);
              if (d < best) best = d;
            }
          }
    }
    out[i] = Math.min(best, SEARCH_CAP_M);
  }
  return out;
}

function measure(name: string, clip: string, points: FigurePoints): FigureCheck {
  for (const m of points.meshes.all) m.skeleton.update();
  const triParts: number[] = [];
  for (const m of points.meshes.sources) for (const v of skinnedTriangles(m)) triParts.push(v);
  const all: number[] = [];
  for (const p of points.body) for (const v of skinned(p)) all.push(v);
  const d = surfaceDistances(new Float32Array(all), new Float32Array(triParts));
  const sorted = Array.from(d).sort((a, b) => a - b);
  // Joint dots sit on their bone's origin: compare with the bone's world position.
  const sk = points.skeleton;
  const skPos = skinned(sk);
  const size = sk.geometry.getAttribute('aSize') as BufferAttribute;
  const index = sk.geometry.getAttribute('skinIndex') as BufferAttribute;
  const weight = sk.geometry.getAttribute('skinWeight') as BufferAttribute;
  let jointMax = 0;
  const origin = new Vector3();
  for (let i = 0; i < size.count; i += 1) {
    if (size.getX(i) < 0.03 || weight.getY(i) !== 0) continue;
    const bone = sk.skeleton.bones[index.getX(i)];
    if (!bone) continue;
    // The head centre and crown are offsets on the head bone, not its origin.
    if (bone.name === 'head') continue;
    origin.setFromMatrixPosition(bone.matrixWorld);
    jointMax = Math.max(
      jointMax,
      Math.hypot(
        (skPos[i * 3] ?? 0) - origin.x,
        (skPos[i * 3 + 1] ?? 0) - origin.y,
        (skPos[i * 3 + 2] ?? 0) - origin.z,
      ),
    );
  }
  // Bone dots follow each other along a segment: their median gap is the spacing on screen.
  const gaps: number[] = [];
  let previous = -1;
  for (let i = 0; i < size.count; i += 1) {
    if (size.getX(i) >= 0.03) continue;
    if (previous >= 0)
      gaps.push(
        Math.hypot(
          (skPos[i * 3] ?? 0) - (skPos[previous * 3] ?? 0),
          (skPos[i * 3 + 1] ?? 0) - (skPos[previous * 3 + 1] ?? 0),
          (skPos[i * 3 + 2] ?? 0) - (skPos[previous * 3 + 2] ?? 0),
        ),
      );
    previous = i;
  }
  gaps.sort((a, b) => a - b);
  return {
    rig: name,
    clip,
    points: sorted.length,
    meanM: sorted.reduce((s, x) => s + x, 0) / Math.max(1, sorted.length),
    p99M: sorted[Math.floor(sorted.length * 0.99)] ?? 0,
    maxM: sorted[sorted.length - 1] ?? 0,
    jointMaxM: jointMax,
    skeletonDots: size.count,
    boneDotGapM: gaps[Math.floor(gaps.length / 2)] ?? 0,
    dotSizeM: points.levels[0]?.sizeM ?? 0,
  };
}

/**
 * Check one character: `files` are its GLB URLs per level (lod0, lod1,
 * lod2; one entry for a single-level figure). Two rigs share the buffers;
 * the second is placed elsewhere, turned, and plays `clips[1]`.
 */
export async function checkCharacterPoints(
  files: readonly string[],
  clips: readonly [ClipName, ClipName],
  atS: number,
): Promise<FigureCheck[]> {
  // The humans are meshopt-packed (tools/assets/pack_glb.py).
  const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
  const gltfs = await Promise.all(files.map((f) => loader.loadAsync(f)));
  return checkLevels(
    gltfs.map((g, i) => ({ lod: LODS[i] ?? 'lod0', scene: g.scene, clips: g.animations })),
    clips,
    atS,
  );
}

/**
 * Limits [D], just above what the shipped figures measure (2026-11-12, before
 * the humans were packed: body points p99 ≤ 10.5 mm, max ≤ 22.9 mm from the
 * posed surface; the largest at sharply bent joints, where blending weights
 * across a triangle differs slightly from blending its skinned corners; joint
 * dots exact). A mistake in bind spaces, bone order or how the vertex data is
 * read is decimetres to metres. The skeleton overlay: about 300 dots a figure,
 * line dots BONE_DOT_SPACING_M (14 mm) apart when posed; spaced in the packed
 * files' quantized units instead, it had 3 M. Body dots: their diameter comes
 * from the sampled area per point (SIZE_PER_SPACING times the spacing), a few
 * to a few tens of millimetres a figure; taken from the area in quantized
 * units² instead it was 10^4 times that, every dot at the shader's 28 px cap.
 */
export const POINTS_LIMITS = {
  p99M: 0.015,
  maxM: 0.035,
  jointMaxM: 0.0005,
  skeletonDotsMax: 1500,
  boneDotGapM: [0.01, 0.018] as const,
  dotSizeM: [0.002, 0.06] as const,
};

/** What a figure exceeds of POINTS_LIMITS (empty: on the limits). */
export function offLimits(r: FigureCheck, limits = POINTS_LIMITS): string[] {
  const out: string[] = [];
  if (r.p99M > limits.p99M)
    out.push(`p99 ${(r.p99M * 1000).toFixed(1)} mm > ${limits.p99M * 1000} mm`);
  if (r.maxM > limits.maxM)
    out.push(`max ${(r.maxM * 1000).toFixed(1)} mm > ${limits.maxM * 1000} mm`);
  if (r.jointMaxM > limits.jointMaxM) out.push(`joints ${(r.jointMaxM * 1000).toFixed(2)} mm`);
  if (r.skeletonDots > limits.skeletonDotsMax) out.push(`${r.skeletonDots} skeleton dots`);
  if (r.boneDotGapM < limits.boneDotGapM[0] || r.boneDotGapM > limits.boneDotGapM[1])
    out.push(`bone dots ${(r.boneDotGapM * 1000).toFixed(1)} mm apart`);
  if (r.dotSizeM < limits.dotSizeM[0] || r.dotSizeM > limits.dotSizeM[1])
    out.push(`body dots ${(r.dotSizeM * 1000).toFixed(1)} mm across`);
  return out;
}

/**
 * Figures over POINTS_LIMITS when this check entered the gate (2026-11-14), by
 * `<character> <clip>`: open, not passing. The carer kneeling bends the knees and
 * hips furthest, where a blend across a triangle departs most from blending its
 * skinned corners; whether the limit or the rig's weights should move is an
 * open question. Each is pinned just above what it measures, so it cannot get
 * worse unnoticed (judgeFigure); pointsOnFigures.test.ts fails once none of
 * its figures is over the limit any more (remove the entry then).
 */
export const POINTS_OPEN: Readonly<Record<string, { p99M: number }>> = {
  // p99, 2026-11-14: node (textures left out) lod0 17.0 mm, lod0+1+2 17.0 mm, lod1 within 15 mm;
  // browser (points_check.mjs) lod0 16.4, lod1 18.3, lod0+1+2 16.4 mm. Before the humans were
  // packed (467817f, browser): 15.3, 15.9, 15.3 mm.
  // Cause (measured 2026-11-14): the points over the limit sit at the knees and the left ankle, on
  // vertices with blended weights (heaviest 0.59-0.73, the other knee bone second) in the kneel's
  // ~130° flexion, where linear-blend skinning of interpolated weights pulls the surface off the
  // posed figure; packing adds the rest (15.3-15.9 mm before it). One smoothing pass over the
  // calf-weighted vertices' weights took p99 from 17.0 to 11.2 mm but moved the posed mesh up to
  // 13.4 mm in Walking, so the pin stays (engineering review, decision (c)); smoother knee and ankle
  // weights, reviewed in the kneel and the walk, are a BODY-B rig item, not a points fix.
  'caregiver_male KneelToHelp': { p99M: 0.019 },
};

/**
 * A figure's verdict: `ok` within POINTS_LIMITS; `open` a figure of a
 * POINTS_OPEN entry over only its p99, and no further than pinned; `fail`
 * anything else.
 */
export function judgeFigure(
  character: CharacterId,
  r: FigureCheck,
): { verdict: 'ok' | 'open' | 'fail'; reasons: string[] } {
  const reasons = offLimits(r);
  const open = POINTS_OPEN[`${character} ${r.clip}`];
  if (reasons.length === 0) return { verdict: 'ok', reasons };
  if (!open) return { verdict: 'fail', reasons };
  if (reasons.some((x) => !x.startsWith('p99')) || r.p99M > open.p99M)
    return {
      verdict: 'fail',
      reasons: [...reasons, `its POINTS_OPEN entry allows p99 ${open.p99M * 1000} mm`],
    };
  return { verdict: 'open', reasons };
}

/** The two clips each figure is checked in: a carer's working poses, a resident's night. */
export function checkClips(character: CharacterId): [ClipName, ClipName] {
  return character.startsWith('caregiver')
    ? ['KneelToHelp', 'Walking']
    : ['LyingInBed', 'WalkingWithAid'];
}

/** Every level-of-detail set the site draws: the twin's LOD0, the ward's LOD1, the wing's three on one rig. */
export function pointSets(): { name: string; character: CharacterId; lods: Lod[] }[] {
  return CHARACTER_IDS.flatMap((character) => [
    { name: `${character} lod0`, character, lods: ['lod0'] as Lod[] },
    { name: `${character} lod1`, character, lods: ['lod1'] as Lod[] },
    { name: `${character} lod0+1+2`, character, lods: [...LODS] },
  ]);
}

/** Check one character from its loaded levels (finest first); see checkCharacterPoints. */
export function checkLevels(
  levels: readonly LoadedLod[],
  clips: readonly [ClipName, ClipName],
  atS: number,
): FigureCheck[] {
  const body = createBodyPointsMaterial('#7c6cff', 1.4);
  const skeleton = createSkeletonMaterial('#ff9f7a', '#fff3ea');
  const scene = new Group();
  const results: FigureCheck[] = [];
  const placements = [
    { p: new Vector3(3.2, 0.45, -1.7), yaw: 1.1 },
    { p: new Vector3(-6.5, 0, 4.2), yaw: -2.3 },
  ];
  const attached: FigurePoints[] = [];
  for (let k = 0; k < 2; k += 1) {
    const rig = buildHumanRig(levels);
    const place = placements[k];
    if (place) {
      rig.root.position.copy(place.p);
      rig.root.rotation.y = place.yaw;
    }
    // An enclosing transform like a ward slot (mirrored apartments flip x).
    const slot = new Group();
    slot.matrixAutoUpdate = false;
    slot.matrix.copy(new Matrix4().makeScale(k === 1 ? -1 : 1, 1, 1));
    slot.add(rig.root);
    scene.add(slot);
    const clip = clips[k] ?? clips[0];
    const action = rig.actions.get(clip);
    if (!action) throw new Error(`clip ${clip} missing`);
    action.play();
    rig.mixer.update(atS);
    scene.updateMatrixWorld(true);
    const pts = attachFigurePoints(rig.root, rig.root, body, skeleton);
    if (!pts) throw new Error('no points attached');
    attached.push(pts);
  }
  scene.updateMatrixWorld(true);
  attached.forEach((pts, k) => {
    results.push(measure(`${levels.length} level(s) #${k + 1}`, clips[k] ?? '', pts));
  });
  for (const pts of attached) pts.release();
  body.dispose();
  skeleton.dispose();
  return results;
}
