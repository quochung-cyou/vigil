import {
  Box3,
  BoxGeometry,
  CylinderGeometry,
  ExtrudeGeometry,
  Shape,
  SphereGeometry,
  TorusGeometry,
  Vector3,
  type BufferGeometry,
} from 'three';
import { toCreasedNormals } from 'three/examples/jsm/utils/BufferGeometryUtils.js';
import { describe, expect, it } from 'vitest';
import { LEVEL_SEGMENTS, ReducedGeometryCache, reducedGeometry } from './lodGeometry';
import { geometryTriangles } from './sceneStats';

function box(g: BufferGeometry): Box3 {
  g.computeBoundingBox();
  return g.boundingBox ?? new Box3();
}

function expectSameBounds(a: BufferGeometry, b: BufferGeometry, tol = 1e-3) {
  const [ba, bb] = [box(a), box(b)];
  for (const k of ['min', 'max'] as const) {
    expect(ba[k].distanceTo(bb[k])).toBeLessThan(tol);
  }
}

/** A rounded box built exactly as drei's RoundedBox builds it (smoothness 3, the SoftBlock setting). */
function dreiRoundedBox(w: number, h: number, d: number, radius: number): BufferGeometry {
  const eps = 0.00001;
  const shape = new Shape();
  const r = radius - eps;
  shape.absarc(eps, eps, eps, -Math.PI / 2, -Math.PI, true);
  shape.absarc(eps, h - r * 2, eps, Math.PI, Math.PI / 2, true);
  shape.absarc(w - r * 2, h - r * 2, eps, Math.PI / 2, 0, true);
  shape.absarc(w - r * 2, eps, eps, 0, -Math.PI / 2, true);
  const g = new ExtrudeGeometry(shape, {
    depth: d - radius * 2,
    bevelEnabled: true,
    bevelSegments: 8,
    steps: 1,
    bevelSize: radius - eps,
    bevelThickness: radius,
    curveSegments: 3,
  });
  g.center();
  return toCreasedNormals(g, 0.4);
}

describe('reducedGeometry', () => {
  it('keeps a cylinder’s size with fewer sides', () => {
    const src = new CylinderGeometry(1, 1, 1, 28, 1);
    const lo = reducedGeometry(src, 2);
    expect(lo).not.toBeNull();
    expect((lo as CylinderGeometry).parameters.radialSegments).toBe(LEVEL_SEGMENTS[2].cylinderRadial);
    expect(geometryTriangles(lo as BufferGeometry)).toBeLessThan(geometryTriangles(src) / 3);
    // An inscribed n-gon is narrower than the circle by at most r (1 - cos(pi / n)).
    const n = LEVEL_SEGMENTS[2].cylinderRadial;
    expectSameBounds(src, lo as BufferGeometry, 1 - Math.cos(Math.PI / n) + 1e-6);
  });

  it('keeps open-ended shades open', () => {
    const shade = new CylinderGeometry(0.7, 1, 1, 32, 1, true);
    const lo = reducedGeometry(shade, 1) as CylinderGeometry;
    expect(lo.parameters.openEnded).toBe(true);
    expect(lo.parameters.radiusTop).toBe(0.7);
  });

  it('reduces spheres and tori at each level, more at level 2', () => {
    const sphere = new SphereGeometry(1, 24, 16);
    const mid = geometryTriangles(reducedGeometry(sphere, 1) as BufferGeometry);
    const far = geometryTriangles(reducedGeometry(sphere, 2) as BufferGeometry);
    expect(mid).toBeLessThan(geometryTriangles(sphere));
    expect(far).toBeLessThan(mid);
    const torus = new TorusGeometry(0.3, 0.02, 10, 40);
    expect(geometryTriangles(reducedGeometry(torus, 2) as BufferGeometry)).toBeLessThan(
      geometryTriangles(torus) / 4,
    );
  });

  it('rebuilds a drei rounded box with the same bounds, fewer bevels and creased normals', () => {
    const src = dreiRoundedBox(0.6, 0.4, 0.5, 0.05);
    for (const level of [1, 2] as const) {
      const lo = reducedGeometry(src, level) as BufferGeometry;
      expect(lo).not.toBeNull();
      expect(lo.index).toBeNull();
      expect(geometryTriangles(lo)).toBeLessThan(geometryTriangles(src) / 4);
      expectSameBounds(src, lo);
      // Every normal is unit length (creased normals were computed).
      const n = lo.getAttribute('normal');
      const v = new Vector3();
      for (let i = 0; i < n.count; i += 37) expect(v.fromBufferAttribute(n, i).length()).toBeCloseTo(1, 3);
    }
  });

  it('leaves flat or already-coarse geometry alone', () => {
    expect(reducedGeometry(new BoxGeometry(1, 1, 1), 2)).toBeNull();
    expect(reducedGeometry(new CylinderGeometry(1, 1, 1, 6), 2)).toBeNull();
  });
});

describe('ReducedGeometryCache', () => {
  it('returns the source at full detail and reduces a shared geometry once', () => {
    const cache = new ReducedGeometryCache();
    const unit = new CylinderGeometry(1, 1, 1, 28, 1);
    expect(cache.get(unit, 0)).toBe(unit);
    const a = cache.get(unit, 2);
    expect(a).not.toBe(unit);
    expect(cache.get(unit, 2)).toBe(a);
    const flat = new BoxGeometry(1, 1, 1);
    expect(cache.get(flat, 2)).toBe(flat);
    cache.dispose();
  });
});
