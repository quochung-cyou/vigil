import { describe, expect, it } from 'vitest';
import { GUIDE_END_GAP_M, GUIDE_INSET_M, GUIDE_SPACING_M, guideLights } from './guideLights';

describe('guideLights', () => {
  it('lines both long walls of a north-south corridor at even spacing, clear of the ends', () => {
    const lights = guideLights({ min: [8.5, 0], max: [10.9, 20] });
    const west = lights.filter((l) => Math.abs(l.x - (8.5 + GUIDE_INSET_M)) < 1e-9);
    const east = lights.filter((l) => Math.abs(l.x - (10.9 - GUIDE_INSET_M)) < 1e-9);
    expect(west.length).toBe(east.length);
    expect(west.length + east.length).toBe(lights.length);
    expect(lights.every((l) => l.along === 'y')).toBe(true);
    const ys = west.map((l) => l.y);
    for (let i = 1; i < ys.length; i += 1)
      expect((ys[i] as number) - (ys[i - 1] as number)).toBeCloseTo(GUIDE_SPACING_M);
    expect(Math.min(...ys)).toBeGreaterThanOrEqual(GUIDE_END_GAP_M - 1e-9);
    expect(Math.max(...ys)).toBeLessThanOrEqual(20 - GUIDE_END_GAP_M + 1e-9);
  });

  it('runs along x for an east-west corridor and is empty for one too short', () => {
    expect(guideLights({ min: [0, 0], max: [12, 2] }).every((l) => l.along === 'x')).toBe(true);
    expect(guideLights({ min: [0, 0], max: [1, 0.5] })).toEqual([]);
  });
});
