/**
 * Where a scene's triangles come from, by category: the nearest ancestor's
 * `userData.statsCategory` (furniture kind, walls, actors …), else the
 * mesh's geometry type. Merged static batches carry their sources' split in
 * `userData.statsBreakdown` (set by buildBatches), so batched geometry is
 * still attributed to what it was built from. Counts what would be drawn
 * from the visible chain: main-pass triangles and, separately, the
 * triangles of shadow casters (drawn again in every shadow map update).
 * Pure enough to test without WebGL; used by the opt-in SceneStats.
 */
import type { BufferGeometry, InstancedMesh, Mesh, Object3D } from 'three';

export interface CategoryStats {
  meshes: number;
  tris: number;
  casterTris: number;
}

export type StatsBreakdown = ReadonlyMap<string, number>;

/** Triangles one draw of `geometry` produces (index or position count, draw range respected). */
export function geometryTriangles(geometry: BufferGeometry): number {
  const count = geometry.index ? geometry.index.count : (geometry.getAttribute('position')?.count ?? 0);
  return Math.floor(Math.min(count, geometry.drawRange.count) / 3);
}

/** Triangles a mesh draws (instances included). */
export function meshTriangles(mesh: Mesh): number {
  const instances = (mesh as InstancedMesh).isInstancedMesh ? (mesh as InstancedMesh).count : 1;
  return geometryTriangles(mesh.geometry) * instances;
}

/** The category of `o`: its own or nearest ancestor's statsCategory, else null. */
export function categoryOf(o: Object3D): string | null {
  for (let p: Object3D | null = o; p; p = p.parent) {
    const c: unknown = p.userData.statsCategory;
    if (typeof c === 'string') return c;
  }
  return null;
}

/** People are counted apart from what holds them (skinned bodies and point clouds). */
function personOrCategory(o: Object3D): string {
  if ((o as { isSkinnedMesh?: boolean }).isSkinnedMesh) return 'people';
  if ((o as { isPoints?: boolean }).isPoints) return 'people:points';
  return categoryOf(o) ?? `untagged:${(o as Mesh).geometry?.type ?? o.type}`;
}

function add(map: Map<string, CategoryStats>, key: string, tris: number, caster: boolean): void {
  const s = map.get(key) ?? { meshes: 0, tris: 0, casterTris: 0 };
  s.meshes += 1;
  s.tris += tris;
  if (caster) s.casterTris += tris;
  map.set(key, s);
}

/** Triangles by category of every mesh in the visible chain under `root`. */
export function sceneTriangles(root: Object3D): Map<string, CategoryStats> {
  const out = new Map<string, CategoryStats>();
  const visit = (o: Object3D) => {
    if (!o.visible) return;
    const mesh = o as Mesh;
    if (mesh.isMesh || (o as { isPoints?: boolean }).isPoints) {
      const tris = mesh.isMesh ? meshTriangles(mesh) : 0;
      const breakdown = o.userData.statsBreakdown as StatsBreakdown | undefined;
      if (breakdown) {
        for (const [k, t] of breakdown) add(out, k, t, mesh.castShadow);
      } else {
        add(out, personOrCategory(o), tris, mesh.castShadow);
      }
    }
    for (const child of o.children) visit(child);
  };
  visit(root);
  return out;
}

/** Category rows sorted by triangles, with a total row first. */
export function statsRows(stats: ReadonlyMap<string, CategoryStats>): [string, CategoryStats][] {
  const rows = [...stats.entries()].sort((a, b) => b[1].tris - a[1].tris);
  const total = rows.reduce(
    (t, [, s]) => ({
      meshes: t.meshes + s.meshes,
      tris: t.tris + s.tris,
      casterTris: t.casterTris + s.casterTris,
    }),
    { meshes: 0, tris: 0, casterTris: 0 },
  );
  return [['total', total], ...rows];
}

/** `?sceneStats=1` in the hash-router query or the page query (the opt-in SceneStats). */
export function sceneStatsRequested(hash: string, search: string): boolean {
  const query = hash.split('?')[1] ?? search.replace(/^\?/, '');
  return new URLSearchParams(query).get('sceneStats') === '1';
}
