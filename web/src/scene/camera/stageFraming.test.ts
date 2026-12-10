import { describe, expect, it } from 'vitest';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec } from '@/scene/coords';
import { focalPx, viewBasis } from './cameraMath';
import {
  freeViewport,
  insetShift,
  STAGE_AZIMUTH,
  STAGE_ELEVATION,
  STAGE_SCALES,
  stageGoal,
  stageOrbitLimits,
  type StageScale,
} from './stageFraming';

const box = (sx: number, sy: number, sz: number): Vec3[] => {
  const out: Vec3[] = [];
  for (const x of [0, sx]) for (const y of [0, sy]) for (const z of [0, sz]) out.push([x, y, z]);
  return out;
};

/** Pixel offset of a world point from the image centre for a camera at the goal. */
function project(p: Vec3, scale: StageScale, height: number, goal: ReturnType<typeof stageGoal>) {
  const basis = viewBasis(STAGE_AZIMUTH, STAGE_ELEVATION);
  const f = focalPx(height, STAGE_SCALES[scale].fovDeg);
  const s = toSceneVec(p);
  const rel = [s[0] - goal.target[0], s[1] - goal.target[1], s[2] - goal.target[2]];
  const dot = (a: readonly number[], b: readonly number[]) =>
    (a[0] ?? 0) * (b[0] ?? 0) + (a[1] ?? 0) * (b[1] ?? 0) + (a[2] ?? 0) * (b[2] ?? 0);
  const depth = goal.distance + dot(rel, basis.forward);
  return { x: (dot(rel, basis.right) * f) / depth, y: (dot(rel, basis.up) * f) / depth };
}

describe('stageGoal', () => {
  it.each<[StageScale, Vec3[]]>([
    ['object', box(0.46, 0.46, 1.2)],
    ['apartment', box(8.5, 4, 2.4)],
    ['building', box(40, 22, 3)],
    ['macro', box(0.017, 0.017, 0.004)],
    ['macro', box(8.5, 4, 2.4)],
  ])('fits every point of a %s into the free viewport with its margin', (scale, points) => {
    const width = 1600;
    const height = 1000;
    const insets = { left: 360, right: 320, top: 60 };
    const goal = stageGoal(points, scale, width, height, insets);
    const free = freeViewport(width, height, insets);
    const spec = STAGE_SCALES[scale];
    let touches = false;
    for (const p of points) {
      const { x, y } = project(p, scale, height, goal);
      expect(Math.abs(x)).toBeLessThanOrEqual((free.width * (1 - spec.margin)) / 2 + 1e-6);
      expect(Math.abs(y)).toBeLessThanOrEqual((free.height * (1 - spec.margin)) / 2 + 1e-6);
      if (
        Math.abs(Math.abs(x) - (free.width * (1 - spec.margin)) / 2) < 1e-3 ||
        Math.abs(Math.abs(y) - (free.height * (1 - spec.margin)) / 2) < 1e-3
      ) {
        touches = true;
      }
    }
    // The fit is tight: at least one point lands on the margin (no wasted space).
    expect(touches).toBe(true);
    expect(goal.fovDeg).toBe(spec.fovDeg);
    expect(goal.near).toBeGreaterThan(0);
    expect(goal.far).toBeGreaterThan(goal.distance);
  });

  it('frames a focus set (an event) tighter than the whole subject', () => {
    const room = box(8.5, 4, 2.4);
    const event: Vec3[] = [
      [3.6, 2.5, 0],
      [3.6, 1.9, 0.5],
      [3.9, 2.8, 0.4],
    ];
    const whole = stageGoal(room, 'apartment', 1600, 1000);
    const focus = stageGoal(event, 'apartment', 1600, 1000);
    expect(focus.distance).toBeLessThan(whole.distance);
  });

  it('wider insets push the camera back (the subject keeps its margin in less space)', () => {
    const room = box(8.5, 4, 2.4);
    const open = stageGoal(room, 'apartment', 1600, 1000);
    const narrow = stageGoal(room, 'apartment', 1600, 1000, { left: 500, right: 500 });
    expect(narrow.distance).toBeGreaterThan(open.distance);
  });
});

describe('insets contract', () => {
  it('shifts the projection by half the inset difference', () => {
    expect(insetShift({ left: 360, right: 320, top: 60, bottom: 0 })).toEqual({ x: -20, y: -30 });
    expect(insetShift()).toEqual({ x: 0, y: 0 });
  });
  it('never reports a free area below 200 px', () => {
    expect(freeViewport(300, 300, { left: 250, right: 250 })).toEqual({ width: 200, height: 300 });
  });
});

describe('stageOrbitLimits', () => {
  it('keeps the same pixels-per-metre limits on any canvas', () => {
    for (const scale of ['building', 'apartment', 'object', 'macro'] as const) {
      const spec = STAGE_SCALES[scale];
      for (const h of [600, 1000, 1440]) {
        const { minDistance, maxDistance } = stageOrbitLimits(scale, h);
        const f = focalPx(h, spec.fovDeg);
        expect(f / minDistance).toBeCloseTo(spec.maxPxPerM, 6);
        expect(f / maxDistance).toBeCloseTo(spec.minPxPerM, 6);
      }
    }
  });
});
