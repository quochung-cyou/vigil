import {
  Box3,
  BoxGeometry,
  type BufferAttribute,
  type BufferGeometry,
  CylinderGeometry,
  Group,
  InstancedMesh,
  Matrix4,
  Mesh,
  MeshDepthMaterial,
  MeshStandardMaterial,
  SphereGeometry,
  Vector3,
} from 'three';
import { describe, expect, it } from 'vitest';
import { LEVEL_SEGMENTS } from './lodGeometry';
import { geometryTriangles } from './sceneStats';
import {
  bakeGeometry,
  batchKey,
  buildBatches,
  buildLodBatches,
  flipWinding,
  forEachBatchable,
} from './staticBatch';

function scene() {
  const root = new Group();
  root.position.set(10, 0, 0);
  const wood = new MeshStandardMaterial();
  const fabric = new MeshStandardMaterial();
  const a = new Mesh(new BoxGeometry(1, 1, 1), wood);
  a.position.set(1, 0, 0);
  const b = new Mesh(new BoxGeometry(1, 1, 1), wood);
  b.position.set(-1, 0, 0);
  const c = new Mesh(new BoxGeometry(1, 1, 1), fabric);
  root.add(a, b, c);
  root.updateWorldMatrix(true, true);
  return { root, wood, fabric, a, b, c };
}

/** Every triangle's face normal (from winding) points the same way as its vertex normals. */
function outwardFacing(g: BufferGeometry): boolean {
  const pos = g.getAttribute('position');
  const nor = g.getAttribute('normal');
  const idx = g.index;
  const tri = idx ? idx.count / 3 : pos.count / 3;
  const v = [new Vector3(), new Vector3(), new Vector3()];
  const n = new Vector3();
  const face = new Vector3();
  const e1 = new Vector3();
  const e2 = new Vector3();
  for (let t = 0; t < tri; t += 1) {
    const ids = [0, 1, 2].map((k) => (idx ? idx.getX(t * 3 + k) : t * 3 + k));
    ids.forEach((id, k) => v[k]!.fromBufferAttribute(pos, id));
    face.crossVectors(e1.subVectors(v[1]!, v[0]!), e2.subVectors(v[2]!, v[0]!));
    n.fromBufferAttribute(nor, ids[0]!);
    if (face.dot(n) <= 0) return false;
  }
  return true;
}

describe('buildBatches', () => {
  it('merges meshes sharing a material, in the root space, and leaves singletons alone', () => {
    const { root, wood, a, b, c } = scene();
    const { meshes, sources } = buildBatches(root);
    expect(meshes).toHaveLength(1);
    expect(meshes[0]?.material).toBe(wood);
    expect(new Set(sources)).toEqual(new Set([a, b]));
    expect(sources).not.toContain(c);
    // Two unit boxes at x = ±1 in root space (the root's own offset is not baked in).
    const box = meshes[0]!.geometry;
    box.computeBoundingBox();
    expect(box.boundingBox!.min.toArray()).toEqual(new Vector3(-1.5, -0.5, -0.5).toArray());
    expect(box.boundingBox!.max.toArray()).toEqual(new Vector3(1.5, 0.5, 0.5).toArray());
    expect(box.getAttribute('position').count).toBe(a.geometry.getAttribute('position').count * 2);
    expect(box.index!.count).toBe(a.geometry.index!.count * 2);
  });

  it('keeps transparent, hidden and dynamic meshes out', () => {
    const { root, a, b } = scene();
    const glass = new MeshStandardMaterial({ transparent: true });
    root.add(new Mesh(new BoxGeometry(), glass), new Mesh(new BoxGeometry(), glass));
    b.visible = false;
    a.userData.dynamic = true;
    expect(buildBatches(root).meshes).toHaveLength(0);
  });

  it('separates meshes whose shadow flags differ', () => {
    const { a, b } = scene();
    a.castShadow = true;
    expect(batchKey(a)).not.toBe(batchKey(b));
  });

  it('separates meshes that render differently: depth material, layers, culling, order', () => {
    const { a, b } = scene();
    expect(batchKey(a)).toBe(batchKey(b));
    const variants: ((m: Mesh) => void)[] = [
      (m) => (m.customDepthMaterial = new MeshDepthMaterial()),
      (m) => m.layers.set(2),
      (m) => (m.frustumCulled = false),
      (m) => (m.renderOrder = 3),
    ];
    for (const change of variants) {
      const copy = a.clone();
      change(copy);
      expect(batchKey(copy)).not.toBe(batchKey(b));
    }
  });

  it('copies the render flags of its sources to the batch', () => {
    const { root, a, b } = scene();
    for (const m of [a, b]) {
      m.castShadow = true;
      m.receiveShadow = true;
      m.renderOrder = 2;
    }
    const batch = buildBatches(root).meshes[0]!;
    expect([batch.castShadow, batch.receiveShadow, batch.renderOrder]).toEqual([true, true, 2]);
  });

  it('prunes whole subtrees marked noBatch, and leaves instanced meshes alone', () => {
    const { root, wood } = scene();
    const moving = new Group();
    moving.userData.noBatch = true;
    moving.add(new Mesh(new BoxGeometry(), wood), new Mesh(new BoxGeometry(), wood));
    root.add(moving);
    root.add(new InstancedMesh(new BoxGeometry(), wood, 4));
    root.updateWorldMatrix(true, true);
    const { sources } = buildBatches(root);
    expect(sources).toHaveLength(2);
    for (const s of sources) expect(s.parent).toBe(root);
    const seen: Mesh[] = [];
    forEachBatchable(root, (m) => seen.push(m));
    expect(seen.some((m) => m.parent === moving)).toBe(false);
  });

  it('bakes rotation and non-uniform scale', () => {
    const { root, wood } = scene();
    const tall = new Mesh(new BoxGeometry(1, 1, 1), wood);
    tall.scale.set(1, 3, 1);
    tall.rotation.z = Math.PI / 2;
    tall.position.set(0, 5, 0);
    root.add(tall);
    root.updateWorldMatrix(true, true);
    const merged = buildBatches(root).meshes[0]!.geometry;
    merged.computeBoundingBox();
    // The 3 m tall box lies on its side around y = 5: x spans ±1.5, y 4.5..5.5.
    expect(merged.boundingBox!.min.y).toBeCloseTo(-0.5, 6);
    expect(merged.boundingBox!.max.y).toBeCloseTo(5.5, 6);
    expect(merged.boundingBox!.min.x).toBeCloseTo(-1.5, 6);
    expect(merged.boundingBox!.max.x).toBeCloseTo(1.5, 6);
    expect(outwardFacing(merged)).toBe(true);
  });
});

describe('mirrored parts', () => {
  it('keeps every face pointing outward after a mirrored bake (indexed)', () => {
    const mirror = new Matrix4().makeScale(-1, 1, 1);
    const naive = new BoxGeometry().applyMatrix4(mirror);
    expect(outwardFacing(naive)).toBe(false);
    expect(outwardFacing(bakeGeometry(new BoxGeometry(), mirror))).toBe(true);
  });

  it('flips non-indexed geometry too', () => {
    const g = new BoxGeometry().toNonIndexed().applyMatrix4(new Matrix4().makeScale(1, -1, 1));
    expect(outwardFacing(g)).toBe(false);
    flipWinding(g);
    expect(outwardFacing(g)).toBe(true);
  });

  it('does not flip an ordinary transform', () => {
    const m = new Matrix4().makeRotationY(1).scale(new Vector3(2, 1, 0.5));
    expect(outwardFacing(bakeGeometry(new BoxGeometry(), m))).toBe(true);
  });

  it('batches a mirrored part with a plain one without holes', () => {
    const { root, wood } = scene();
    const mirrored = new Mesh(new BoxGeometry(), wood);
    mirrored.scale.x = -1;
    mirrored.position.set(0, 3, 0);
    root.add(mirrored);
    root.updateWorldMatrix(true, true);
    expect(outwardFacing(buildBatches(root).meshes[0]!.geometry)).toBe(true);
  });
});

describe('buildLodBatches', () => {
  function lodScene() {
    const root = new Group();
    const wood = new MeshStandardMaterial();
    const leaf = new MeshStandardMaterial();
    const near = new Mesh(new CylinderGeometry(1, 1, 1, 28, 1), wood);
    near.position.set(1, 0, 1);
    const far = new Mesh(new CylinderGeometry(1, 1, 1, 28, 1), wood);
    far.position.set(20, 0, 1);
    const ball = new Mesh(new SphereGeometry(0.1, 24, 16), leaf);
    ball.position.set(1.5, 0, 1);
    ball.userData.statsCategory = 'furniture:Plant';
    root.add(near, far, ball);
    root.updateWorldMatrix(true, true);
    return { root, near, far, ball };
  }

  const tris = (ms: Mesh[]) => ms.reduce((t, m) => t + geometryTriangles(m.geometry), 0);

  it('splits full detail by cell, merges the reduced levels whole, and covers single meshes', () => {
    const { root, near, far, ball } = lodScene();
    const b = buildLodBatches(root, 6);
    // Full detail: two cells for the wood cylinders, one for the leaf.
    expect(b.high).toHaveLength(3);
    // Reduced levels: one per material over the whole subtree.
    expect(b.mid).toHaveLength(2);
    expect(b.far).toHaveLength(2);
    expect(new Set(b.sources)).toEqual(new Set([near, far, ball]));
    b.dispose();
  });

  it('draws the same geometry at full detail and fewer triangles at each reduced level', () => {
    const { root } = lodScene();
    const b = buildLodBatches(root, 6);
    const full =
      2 * geometryTriangles(new CylinderGeometry(1, 1, 1, 28, 1)) +
      geometryTriangles(new SphereGeometry(0.1, 24, 16));
    expect(tris(b.high)).toBe(full);
    expect(tris(b.mid)).toBeLessThan(full);
    expect(tris(b.far)).toBeLessThan(tris(b.mid));
    // The breakdown follows the geometry actually drawn.
    const plant = b.far.find((m) => (m.userData.statsBreakdown as Map<string, number>).has('furniture:Plant'));
    expect((plant?.userData.statsBreakdown as Map<string, number>).get('furniture:Plant')).toBe(
      geometryTriangles(plant!.geometry),
    );
    b.dispose();
  });

  it('reuses its merged geometry when the same content mounts again, with the new materials', () => {
    const content = {};
    const first = lodScene();
    const a = buildLodBatches(first.root, 6, content);
    a.dispose();
    // Mounted again (new objects, new materials, as a fresh canvas makes them): nothing merged.
    const second = lodScene();
    const b = buildLodBatches(second.root, 6, content);
    expect(b.high).toHaveLength(a.high.length);
    b.high.forEach((m, i) => expect(m.geometry).toBe(a.high[i]?.geometry));
    b.far.forEach((m, i) => expect(m.geometry).toBe(a.far[i]?.geometry));
    // Drawn with this mount's materials, never the first mount's.
    const now = new Set<unknown>([second.near, second.far, second.ball].map((m) => m.material));
    for (const m of [...b.high, ...b.mid, ...b.far]) expect(now.has(m.material)).toBe(true);
    expect(new Set(b.sources)).toEqual(new Set([second.near, second.far, second.ball]));
    // Content that differs (a part moved) is merged afresh, whatever the key says.
    const moved = lodScene();
    moved.far.position.x = 21;
    moved.root.updateWorldMatrix(true, true);
    const c = buildLodBatches(moved.root, 6, content);
    for (const m of c.high) expect(a.high.some((x) => x.geometry === m.geometry)).toBe(false);
    // And with no key nothing is kept.
    const d = buildLodBatches(lodScene().root, 6);
    for (const m of d.high) expect(c.high.some((x) => x.geometry === m.geometry)).toBe(false);
    for (const x of [b, c, d]) x.dispose();
  });

  it('keeps every level in place (same bounds as full detail, within the reduced facets)', () => {
    const { root } = lodScene();
    const b = buildLodBatches(root, 6);
    const bounds = (ms: Mesh[]) => {
      const box = new Box3();
      for (const m of ms) {
        box.union(new Box3().setFromBufferAttribute(m.geometry.getAttribute('position') as BufferAttribute));
      }
      return box;
    };
    const [h, f] = [bounds(b.high), bounds(b.far)];
    // Unit-radius cylinders: the coarsest n-gon is inside the circle by at most 1 - cos(pi / n) per axis.
    const facet = Math.SQRT2 * (1 - Math.cos(Math.PI / LEVEL_SEGMENTS[2].cylinderRadial)) + 1e-6;
    expect(h.min.distanceTo(f.min)).toBeLessThan(facet);
    expect(h.max.distanceTo(f.max)).toBeLessThan(facet);
    b.dispose();
  });
});
