import { describe, expect, it } from 'vitest';
import type { LightMode } from '@/data/contract';
import { designGeometry } from './designFixture';
import { explodeOffsets } from './explode';
import { eyeAzimuth, headSurfacePoint } from './headGeometry';
import { approachLevels, ringLevels } from './lightRingMath';
import { robotDimensions } from './robotDimensions';
import { poseFromState, readScalar } from './robotPose';

const dims = robotDimensions(designGeometry);

describe('explodeOffsets', () => {
  it('is zero when assembled', () => {
    const o = explodeOffsets(dims, 0);
    expect([o.ring, o.dome, ...o.neck, o.head, o.wheels, o.bumper].every((v) => v === 0)).toBe(
      true,
    );
  });

  it('keeps parts in vertical order when exploded', () => {
    const o = explodeOffsets(dims, 1);
    const order = [o.ring, o.dome, ...o.neck, o.head];
    for (let i = 1; i < order.length; i++) expect(order[i]!).toBeGreaterThan(order[i - 1]!);
    expect(o.wheels).toBeGreaterThan(0);
    expect(o.bumper).toBeLessThan(0);
  });

  it('grows monotonically with k and scales with the robot', () => {
    expect(explodeOffsets(dims, 0.5).head).toBeLessThan(explodeOffsets(dims, 0.9).head);
    const big = robotDimensions({ ...designGeometry, baseHeightM: 0.68 });
    expect(explodeOffsets(big, 1).head).toBeCloseTo(explodeOffsets(dims, 1).head * 2);
  });
});

describe('ringLevels', () => {
  const modes: LightMode[] = ['Off', 'AmberPath', 'Attention', 'Talking'];

  it('stays within [0, 1] for every mode', () => {
    for (const mode of modes) {
      for (let t = 0; t < 3; t += 0.037) {
        const l = ringLevels(mode, t);
        for (const v of [l.ring, l.pool, l.point]) {
          expect(v).toBeGreaterThanOrEqual(0);
          expect(v).toBeLessThanOrEqual(1);
        }
      }
    }
  });

  it('is dark when off and steady on the amber path', () => {
    expect(ringLevels('Off', 1.3)).toEqual({ ring: 0, pool: 0, point: 0 });
    expect(ringLevels('AmberPath', 0.2)).toEqual(ringLevels('AmberPath', 7.9));
  });

  it('pulses at 1 Hz for attention', () => {
    expect(ringLevels('Attention', 0.3).ring).toBeCloseTo(ringLevels('Attention', 1.3).ring);
    expect(ringLevels('Attention', 0).ring).toBeCloseTo(1);
    expect(ringLevels('Attention', 0.5).ring).toBeCloseTo(0.35);
  });

  it('flickers but never goes dark while talking', () => {
    const values = Array.from({ length: 200 }, (_, i) => ringLevels('Talking', i * 0.01).ring);
    expect(Math.min(...values)).toBeGreaterThanOrEqual(0.55);
    expect(Math.max(...values) - Math.min(...values)).toBeGreaterThan(0.2);
  });

  it('fades between levels', () => {
    const from = { ring: 0, pool: 0, point: 0 };
    const to = { ring: 1, pool: 1, point: 1 };
    const half = approachLevels(from, to, 0.05);
    expect(half.ring).toBeGreaterThan(0);
    expect(half.ring).toBeLessThan(1);
  });
});

describe('head geometry', () => {
  it('puts points on the head ellipsoid, left eye on the robot left (scene −z)', () => {
    const [x, y, z] = headSurfacePoint(dims, 0, 0);
    expect([x, y, z]).toEqual([dims.head.radius, 0, -0]);
    const top = headSurfacePoint(dims, 0, Math.PI / 2);
    expect(top[1]).toBeCloseTo(dims.head.height / 2);
    const left = headSurfacePoint(dims, eyeAzimuth(dims), 0);
    expect(left[2]).toBeLessThan(0);
    expect(-left[2] * 2).toBeCloseTo(dims.head.eyeSpacing);
  });
});

describe('robotPose helpers', () => {
  it('reads plain and animated scalars', () => {
    expect(readScalar(0.4)).toBe(0.4);
    expect(readScalar(() => 0.7)).toBe(0.7);
    expect(readScalar(undefined, 2)).toBe(2);
  });

  it('copies the pose fields from a robot state', () => {
    const pose = poseFromState({
      position: [1, 2],
      yawRad: 0.5,
      linearSpeedMS: 0.3,
      neckM: 0.2,
      headPitchRad: -0.3,
      mode: 'Navigating',
      light: 'AmberPath',
      path: [],
      batteryPct: 80,
      towing: null,
      shutterOpen: true,
    });
    expect(pose).toEqual({
      position: [1, 2],
      yawRad: 0.5,
      neckM: 0.2,
      headPitchRad: -0.3,
      light: 'AmberPath',
      shutterOpen: true,
    });
  });
});
