import { describe, expect, it } from 'vitest';
import type { WorldFrame } from '@/data/contract';
import { beamHit, beamRadius, inBedPose } from './radarGeometry';
import { torsoCloud } from './torsoCloud';

describe('beamHit', () => {
  it('meets the bed plane straight below a downward radar', () => {
    const hit = beamHit([0.8, 2.75, 2.38], [0, 0, -1], 0.65, 2.6);
    expect(hit.reached).toBe(true);
    expect(hit.distance).toBeCloseTo(1.73);
    expect(hit.point[2]).toBeCloseTo(0.65);
  });

  it('follows a tilted axis and caps at the range', () => {
    const hit = beamHit([0, 0, 2], [1, 0, -1], 0, 10);
    expect(hit.point[0]).toBeCloseTo(2);
    const far = beamHit([0, 0, 2], [1, 0, -0.01], 0, 3);
    expect(far.reached).toBe(false);
    expect(far.distance).toBe(3);
  });

  it('never reaches a plane when pointing up', () => {
    expect(beamHit([0, 0, 1], [0, 0, 1], 0, 5).reached).toBe(false);
  });
});

describe('beamRadius', () => {
  it('uses half the field of view', () => {
    expect(beamRadius(1, 90)).toBeCloseTo(1);
    expect(beamRadius(1.73, 9.6)).toBeCloseTo(0.145, 3);
  });
});

describe('inBedPose', () => {
  const frame = (t: number, state: string): WorldFrame =>
    ({
      t,
      people: [
        {
          id: 'r1',
          position: [1.15, 2.75],
          yawRad: Math.PI,
          supportHeightM: 0.55,
          truthState: state,
        },
      ],
    }) as unknown as WorldFrame;

  it('takes the first in-bed frame', () => {
    expect(inBedPose([frame(0, 'Standing'), frame(1, 'LyingInBed')], 'r1')).toEqual({
      position: [1.15, 2.75],
      yawRad: Math.PI,
      supportHeightM: 0.55,
    });
    expect(inBedPose([frame(0, 'Standing')], 'r1')).toBeNull();
  });
});

describe('torsoCloud', () => {
  it('produces the requested points deterministically', () => {
    const a = torsoCloud(1200, 3);
    const b = torsoCloud(1200, 3);
    expect(a.count).toBe(1200);
    expect(a.positions).toEqual(b.positions);
  });

  it('weights only the chest, between 0 and 1, and stays above the mattress', () => {
    const cloud = torsoCloud(2000, 1);
    let moving = 0;
    for (let i = 0; i < cloud.count; i++) {
      const w = cloud.weights[i]!;
      expect(w).toBeGreaterThanOrEqual(0);
      expect(w).toBeLessThanOrEqual(1);
      expect(cloud.positions[i * 3 + 2]!).toBeGreaterThan(-0.01);
      if (w > 0) moving++;
    }
    expect(moving).toBeGreaterThan(200);
    expect(moving).toBeLessThan(1500);
  });
});
