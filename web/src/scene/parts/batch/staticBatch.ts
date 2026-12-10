/**
 * Static batching: merge every static mesh of a subtree that shares a
 * material and render flags into one mesh, with the geometry transformed
 * into the subtree root's space. Hundreds of furniture parts become a
 * handful of draw calls; the WebGL submission cost (main-thread time per
 * frame) and the per-draw GPU state changes fall with them.
 *
 * Only for objects that never move, change or toggle after mount. Anything
 * else stays out:
 *  - hidden objects, and whole subtrees marked `userData.noBatch = true`
 *    (movable items, pieces re-shaped by the wall cutaway, layer-toggled
 *    overlays: their own visibility must keep working);
 *  - meshes marked `userData.dynamic = true`, transparent, multi-material,
 *    instanced, skinned or morphing meshes.
 * Meshes are grouped by everything that makes them render differently
 * (material, shadow flags, custom depth materials, layers, render order,
 * culling, attribute layout), so a batch draws exactly what its sources
 * drew. Parts with a mirrored transform get their winding flipped when
 * baked, so back-face culling still sees their outside.
 * Pure enough to test without WebGL.
 */
import { Matrix4, Mesh, Vector3, type BufferAttribute, type BufferGeometry, type Object3D } from 'three';
import { mergeGeometries } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
import { cellKey } from './lod';
import { ReducedGeometryCache } from './lodGeometry';
import { categoryOf, geometryTriangles } from './sceneStats';

/** Group key of a mesh, or null when it must not be batched. */
export function batchKey(mesh: Mesh): string | null {
  const material = mesh.material;
  if (Array.isArray(material)) return null;
  const anyMesh = mesh as Mesh & { isInstancedMesh?: boolean; isSkinnedMesh?: boolean };
  if (anyMesh.isInstancedMesh || anyMesh.isSkinnedMesh) return null;
  if (material.transparent || mesh.userData.dynamic === true) return null;
  if (mesh.morphTargetInfluences?.length) return null;
  const g = mesh.geometry;
  if (Object.keys(g.morphAttributes).length) return null;
  const attrs = Object.keys(g.attributes)
    .sort()
    .map((name) => {
      const a = g.getAttribute(name);
      return `${name}:${a.itemSize}:${a.normalized ? 'n' : '-'}`;
    })
    .join(',');
  return [
    material.uuid,
    mesh.customDepthMaterial?.uuid ?? '-',
    mesh.customDistanceMaterial?.uuid ?? '-',
    mesh.castShadow ? 'c' : '-',
    mesh.receiveShadow ? 'r' : '-',
    mesh.frustumCulled ? 'f' : '-',
    mesh.layers.mask,
    mesh.renderOrder,
    g.index ? 'i' : 'n',
    attrs,
  ].join('|');
}

/**
 * Call `fn` for every visible mesh under `root` (root excluded), skipping
 * hidden objects and subtrees marked `userData.noBatch`.
 */
export function forEachBatchable(root: Object3D, fn: (mesh: Mesh) => void): void {
  const visit = (o: Object3D) => {
    if (!o.visible || o.userData.noBatch === true) return;
    if ((o as Mesh).isMesh) fn(o as Mesh);
    for (const child of o.children) visit(child);
  };
  for (const child of root.children) visit(child);
}

/** Reverse the winding of every triangle (indexed or not), in place. */
export function flipWinding(g: BufferGeometry): void {
  const index = g.index;
  if (index) {
    const a = index.array;
    for (let i = 0; i + 2 < a.length; i += 3) {
      const t = a[i + 1] as number;
      a[i + 1] = a[i + 2] as number;
      a[i + 2] = t;
    }
    index.needsUpdate = true;
    return;
  }
  for (const name of Object.keys(g.attributes)) {
    const attr = g.getAttribute(name) as BufferAttribute;
    const n = attr.itemSize;
    const arr = attr.array;
    for (let v = 0; v + 2 < attr.count; v += 3) {
      for (let k = 0; k < n; k += 1) {
        const i1 = (v + 1) * n + k;
        const i2 = (v + 2) * n + k;
        const t = arr[i1] as number;
        arr[i1] = arr[i2] as number;
        arr[i2] = t;
      }
    }
    attr.needsUpdate = true;
  }
}

/** A copy of `geometry` with `matrix` baked in (winding fixed for mirrored matrices). */
export function bakeGeometry(geometry: BufferGeometry, matrix: Matrix4): BufferGeometry {
  const g = geometry.clone().applyMatrix4(matrix);
  if (matrix.determinant() < 0) flipWinding(g);
  return g;
}

/** The geometry a source mesh is drawn with in a batch (its own, or a reduced version). */
type GeometryOf = (mesh: Mesh) => BufferGeometry;

/**
 * One merged mesh drawing `list` (all sharing a batch key) with `geometryOf`
 * baked into the root's space, render flags copied from the first source, and
 * the sources' triangle split (sceneStats) recorded. Null if merging fails.
 */
function mergeGroup(list: readonly Mesh[], toRoot: Matrix4, geometryOf: GeometryOf): Mesh | null {
  const rel = new Matrix4();
  const breakdown = new Map<string, number>();
  const parts: BufferGeometry[] = list.map((m) => {
    rel.multiplyMatrices(toRoot, m.matrixWorld);
    const g = geometryOf(m);
    const key = categoryOf(m) ?? `untagged:${m.geometry.type}`;
    breakdown.set(key, (breakdown.get(key) ?? 0) + geometryTriangles(g));
    return bakeGeometry(g, rel);
  });
  const merged = mergeGeometries(parts, false);
  for (const p of parts) p.dispose();
  if (!merged) return null;
  merged.computeBoundingSphere();
  return batchMesh(merged, list, breakdown);
}

/** The merged mesh for `list`: `merged` drawn with the first source's material and render flags. */
function batchMesh(
  merged: BufferGeometry,
  list: readonly Mesh[],
  breakdown: Map<string, number>,
): Mesh {
  const first = list[0] as Mesh;
  const batch = new Mesh(merged, first.material);
  batch.userData.statsBreakdown = breakdown;
  batch.castShadow = first.castShadow;
  batch.receiveShadow = first.receiveShadow;
  batch.frustumCulled = first.frustumCulled;
  batch.layers.mask = first.layers.mask;
  batch.renderOrder = first.renderOrder;
  if (first.customDepthMaterial) batch.customDepthMaterial = first.customDepthMaterial;
  if (first.customDistanceMaterial) batch.customDistanceMaterial = first.customDistanceMaterial;
  batch.name = `batch(${list.length})`;
  return batch;
}

/** Batchable meshes under `root` grouped by batch key (and by `extraKey`, if given). */
function groupBatchable(root: Object3D, extraKey?: (mesh: Mesh) => string): Map<string, Mesh[]> {
  const groups = new Map<string, Mesh[]>();
  forEachBatchable(root, (mesh) => {
    const key = batchKey(mesh);
    if (!key) return;
    const k = extraKey ? `${key}#${extraKey(mesh)}` : key;
    const list = groups.get(k);
    if (list) list.push(mesh);
    else groups.set(k, [mesh]);
  });
  return groups;
}

export interface Batches {
  /** One merged mesh per group of two or more meshes, in the root's space. */
  meshes: Mesh[];
  /** The meshes now drawn by a batch (hide them). */
  sources: Mesh[];
}

/**
 * Batch the static meshes under `root` (world matrices must be up to date).
 * Groups of a single mesh are left alone (nothing to gain).
 */
export function buildBatches(root: Object3D): Batches {
  const toRoot = new Matrix4().copy(root.matrixWorld).invert();
  const meshes: Mesh[] = [];
  const sources: Mesh[] = [];
  for (const list of groupBatchable(root).values()) {
    if (list.length < 2) continue;
    const batch = mergeGroup(list, toRoot, (m) => m.geometry);
    if (!batch) continue;
    meshes.push(batch);
    sources.push(...list);
  }
  return { meshes, sources };
}

export interface LodBatches {
  /** Full detail, one merged mesh per batch key and spatial cell (frustum-culled per cell). */
  high: Mesh[];
  /** Reduced detail (level 1), one merged mesh per batch key over the whole subtree. */
  mid: Mesh[];
  /** Coarsest detail (level 2), likewise whole. */
  far: Mesh[];
  /** Every mesh now drawn by the batches (hide them). */
  sources: Mesh[];
  /** Frees the merged and the reduced geometries. */
  dispose(): void;
}

/**
 * Batch the static meshes under `root` at three detail levels (lodGeometry):
 * full detail split by spatial cell of `cellM` metres (scene x, z in the
 * root's space) so close views frustum-cull what is off screen, and the two
 * reduced levels merged whole (a few draws: they are light enough that
 * culling would not pay for the extra draw calls). Every batchable mesh is
 * included (a single mesh still needs its reduced versions). Built once;
 * the caller shows one level at a time.
 */
export function buildLodBatches(root: Object3D, cellM: number, sessionKey?: object): LodBatches {
  const toRoot = new Matrix4().copy(root.matrixWorld).invert();
  const cache = new ReducedGeometryCache();
  const centre = new Vector3();
  const cellOf = (m: Mesh) => {
    if (!m.geometry.boundingSphere) m.geometry.computeBoundingSphere();
    centre.copy(m.geometry.boundingSphere?.center ?? centre.set(0, 0, 0));
    centre.applyMatrix4(m.matrixWorld).applyMatrix4(toRoot);
    return cellKey(centre.x, centre.z, cellM);
  };
  const byCell = groupBatchable(root, cellOf);
  const whole = groupBatchable(root);
  const sources = [...whole.values()].flat();
  // The same content mounted again (the care home re-entered): its merged geometry is reused,
  // drawn with this mount's materials. The signature proves the sources are the same shapes in
  // the same places, group by group.
  const signature = sessionKey
    ? `${cellM}|${groupsSignature(byCell, toRoot)}|${groupsSignature(whole, toRoot)}`
    : '';
  const kept = sessionKey ? sessionBatches.get(sessionKey) : undefined;
  const reuse = kept?.signature === signature ? kept : undefined;
  // Per level, group by group: the batch mesh, or null where merging failed.
  const aligned = [byCell, whole, whole].map((groups, level) =>
    [...groups.values()].map((list, i) => {
      const was = reuse?.levels[level]?.[i];
      if (was === undefined)
        return mergeGroup(list, toRoot, (m) => cache.get(m.geometry, level as 0 | 1 | 2));
      return was && batchMesh(was.geometry, list, was.breakdown);
    }),
  );
  if (sessionKey && !reuse) {
    sessionBatches.set(sessionKey, {
      signature,
      levels: aligned.map((meshes) =>
        meshes.map((m) =>
          m
            ? { geometry: m.geometry, breakdown: m.userData.statsBreakdown as Map<string, number> }
            : null,
        ),
      ),
    });
  }
  const [high = [], mid = [], far = []] = aligned.map((meshes) =>
    meshes.filter((m): m is Mesh => m !== null),
  );
  return {
    high,
    mid,
    far,
    sources,
    dispose() {
      // GPU buffers only: a geometry kept for the session uploads again when next drawn.
      for (const m of [...high, ...mid, ...far]) m.geometry.dispose();
      cache.dispose();
    },
  };
}

/** One level's merged geometry per group, for the next mount of the same content. */
interface KeptBatches {
  signature: string;
  levels: ({ geometry: BufferGeometry; breakdown: Map<string, number> } | null)[][];
}

/** Merged geometry by content (e.g. the care home's drawn layout), for the session. */
const sessionBatches = new WeakMap<object, KeptBatches>();

/**
 * What a set of groups is made of: per group, each source's vertex and
 * index counts and its matrix relative to the batch root (rounded to 0.1 mm
 * and 1e-6): the same content mounted again gives the same string.
 */
export function groupsSignature(groups: Map<string, Mesh[]>, toRoot: Matrix4): string {
  const rel = new Matrix4();
  const parts: string[] = [];
  for (const list of groups.values()) {
    parts.push(`#${list.length}`);
    for (const m of list) {
      rel.multiplyMatrices(toRoot, m.matrixWorld);
      const g = m.geometry;
      const pos = g.getAttribute('position');
      parts.push(
        `${pos?.count ?? 0}/${g.index?.count ?? 0}:${rel.elements.map((e) => Math.round(e * 1e4)).join(',')}`,
      );
    }
  }
  return parts.join(';');
}
