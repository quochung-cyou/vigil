import { describe, expect, it } from 'vitest';
import type { Layout } from '@/data/contract';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec, type SceneVec3 } from '@/scene/coords';
import { archGoal, clipPlanes, orbitLimits } from './cameraGoal';
import {
  boxCorners,
  centerOf,
  fitDistance,
  fitZoom,
  focalPx,
  ISO_FOV_DEG,
  layoutCorners,
  viewBasis,
  type ViewBasis,
} from './cameraMath';
import { BEDSIDE_HALF_M, FOLLOW_HALF_M } from './presetGoal';

// The twin's default screen: 1600×1000 with panels top 70, right 390, bottom 110.
const CANVAS = { w: 1600, h: 1000 };
const AVAIL = { w: 1600 - 390, h: 1000 - 70 - 110 };
const MARGIN = 0.1;

const flat: Layout = {
  name: 'flat',
  ceilingHeightM: 2.6,
  rooms: [
    {
      id: 'r',
      name: 'Apartment',
      kind: 'Bedroom',
      floor: 'Oak',
      polygon: [
        [0, 0],
        [8.5, 0],
        [8.5, 4],
        [0, 4],
      ],
    },
  ],
  walls: [],
  openings: [],
  furniture: [],
  zones: [],
};

const dot = (a: SceneVec3, b: SceneVec3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

/** Largest on-screen offset (pixels) of the points from the target, per axis, for a perspective camera. */
function perspectiveExtent(
  points: readonly Vec3[],
  target: SceneVec3,
  basis: ViewBasis,
  focal: number,
  d: number,
) {
  let x = 0;
  let y = 0;
  for (const p of points) {
    const s = toSceneVec(p);
    const rel: SceneVec3 = [s[0] - target[0], s[1] - target[1], s[2] - target[2]];
    const depth = d + dot(rel, basis.forward);
    x = Math.max(x, (Math.abs(dot(rel, basis.right)) * focal) / depth);
    y = Math.max(y, (Math.abs(dot(rel, basis.up)) * focal) / depth);
  }
  return { x, y };
}

/** The same for the former orthographic camera at this zoom (pixels per metre). */
function orthoExtent(points: readonly Vec3[], target: SceneVec3, basis: ViewBasis, zoom: number) {
  let x = 0;
  let y = 0;
  for (const p of points) {
    const s = toSceneVec(p);
    const rel: SceneVec3 = [s[0] - target[0], s[1] - target[1], s[2] - target[2]];
    x = Math.max(x, Math.abs(dot(rel, basis.right)) * zoom);
    y = Math.max(y, Math.abs(dot(rel, basis.up)) * zoom);
  }
  return { x, y };
}

const presets: [string, Vec3[]][] = [
  ['overview', layoutCorners(flat)],
  ['bedside', boxCorners([1.2, 2.7], BEDSIDE_HALF_M, 1.4)],
  ['robot-follow', boxCorners([3, 1.5], FOLLOW_HALF_M, 1.2)],
];

describe('fitDistance (long lens) reproduces the orthographic framing', () => {
  const basis = viewBasis(Math.PI / 4);
  const focal = focalPx(CANVAS.h, ISO_FOV_DEG);

  for (const [name, points] of presets) {
    it(`${name}: same on-screen extent as fitZoom on the binding axis, close on the other, inside the free area`, () => {
      const target = centerOf(points);
      const d = fitDistance(points, target, basis, focal, AVAIL.w, AVAIL.h, MARGIN);
      const persp = perspectiveExtent(points, target, basis, focal, d);
      const ortho = orthoExtent(
        points,
        target,
        basis,
        fitZoom(points, basis, AVAIL.w, AVAIL.h, MARGIN),
      );
      const halfW = (AVAIL.w * (1 - MARGIN)) / 2;
      const halfH = (AVAIL.h * (1 - MARGIN)) / 2;
      // Everything fits.
      expect(persp.x).toBeLessThanOrEqual(halfW + 1e-6);
      expect(persp.y).toBeLessThanOrEqual(halfH + 1e-6);
      // The binding axis fills the free area exactly, like the orthographic fit.
      const bindsX = Math.abs(persp.x - halfW) < 1e-6;
      const bindsY = Math.abs(persp.y - halfH) < 1e-6;
      expect(bindsX || bindsY).toBe(true);
      expect(bindsX ? ortho.x : ortho.y).toBeCloseTo(bindsX ? halfW : halfH, 6);
      // The long lens changes the other axis by only a few per cent (depth in a 12° view).
      expect(persp.x / ortho.x).toBeGreaterThan(0.93);
      expect(persp.x / ortho.x).toBeLessThan(1.07);
      expect(persp.y / ortho.y).toBeGreaterThan(0.93);
      expect(persp.y / ortho.y).toBeLessThan(1.07);
    });
  }

  it('converges to the orthographic fit as the lens gets longer', () => {
    const points = layoutCorners(flat);
    const target = centerOf(points);
    const zoom = fitZoom(points, basis, AVAIL.w, AVAIL.h, MARGIN);
    const ortho = orthoExtent(points, target, basis, zoom);
    const f = focalPx(CANVAS.h, 0.5);
    const d = fitDistance(points, target, basis, f, AVAIL.w, AVAIL.h, MARGIN);
    const persp = perspectiveExtent(points, target, basis, f, d);
    expect(persp.x / ortho.x).toBeCloseTo(1, 2);
    expect(persp.y / ortho.y).toBeCloseTo(1, 2);
    // Pixels per metre at the target equal the orthographic zoom.
    expect(f / d).toBeCloseTo(zoom, 0);
  });

  it('backs off for a bigger free area of the same aspect only by the lens law', () => {
    const points = layoutCorners(flat);
    const target = centerOf(points);
    const d1 = fitDistance(points, target, basis, focal, AVAIL.w, AVAIL.h, MARGIN);
    const d2 = fitDistance(points, target, basis, focal, AVAIL.w / 2, AVAIL.h / 2, MARGIN);
    expect(d2).toBeGreaterThan(1.9 * d1);
  });
});

describe('archGoal', () => {
  it('puts the camera on the −forward side at the fitted distance', () => {
    const basis = viewBasis(Math.PI / 4);
    const focal = focalPx(CANVAS.h, ISO_FOV_DEG);
    const g = archGoal(layoutCorners(flat), basis, focal, AVAIL.w, AVAIL.h, MARGIN);
    expect(Math.hypot(...g.offset)).toBeCloseTo(g.distance, 6);
    expect(dot(g.offset, basis.forward)).toBeCloseTo(-g.distance, 6);
    expect(g.distance).toBeGreaterThan(20);
  });
});

describe('clipPlanes and orbitLimits', () => {
  it('keeps near tight to the scene and 5 cm close up', () => {
    expect(clipPlanes(0.2).near).toBe(0.05);
    expect(clipPlanes(44).near).toBeCloseTo(11);
    expect(clipPlanes(44).far).toBeGreaterThan(44 * 2);
    expect(clipPlanes(1000).near).toBe(20);
  });

  it('maps the former zoom limits (20-600 px/m) to dolly distances', () => {
    const f = focalPx(1000, ISO_FOV_DEG);
    const { minDistance, maxDistance } = orbitLimits(f);
    expect(f / minDistance).toBeCloseTo(600);
    expect(f / maxDistance).toBeCloseTo(20);
  });
});
