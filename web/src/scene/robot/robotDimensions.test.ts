import { describe, expect, it } from 'vitest';
import { designGeometry as g } from './designFixture';
import { headCenterZ, neckTubes, overallHeight, robotDimensions } from './robotDimensions';

describe('robotDimensions (the shipped vigil-hw design)', () => {
  const dims = robotDimensions(g);

  it('takes the footprint, heights and wheel track from the design', () => {
    expect(dims.baseRadius).toBeCloseTo(0.23);
    expect(dims.baseHeight).toBe(0.34);
    expect(dims.bodyTop + dims.domeRise).toBeCloseTo(0.34);
    expect(dims.head.radius).toBeCloseTo(0.09);
    expect(dims.wheel.radius).toBeCloseTo(0.08);
    expect(dims.wheel.track).toBeCloseTo(g.wheelOffsetM);
    expect(dims.bumper.radius).toBeCloseTo(g.bumperRadiusM);
  });

  it('draws the four casters and the cliff sensors inside the shell', () => {
    expect(dims.casters.at).toHaveLength(4);
    for (const c of dims.cliff)
      expect(Math.hypot(c.mount[0], c.mount[1])).toBeLessThan(dims.baseRadius);
    for (const c of dims.cliff)
      expect(Math.hypot(c.spot[0], c.spot[1])).toBeGreaterThan(dims.baseRadius);
  });

  it('builds a dome whose sphere passes through the rim', () => {
    const { domeSphereRadius: R, domeRise: h, baseRadius: r } = dims;
    expect((R - h) ** 2 + r ** 2).toBeCloseTo(R ** 2, 9);
  });

  it('matches the design height range (DESIGN.md: 0.52-1.22 m)', () => {
    expect(overallHeight(dims, 0)).toBeCloseTo(g.overallHeightM[0], 9);
    expect(overallHeight(dims, g.neckMaxM)).toBeCloseTo(g.overallHeightM[1], 9);
  });

  it('clamps the neck to the design range', () => {
    expect(headCenterZ(dims, 5)).toBe(headCenterZ(dims, g.neckMaxM));
    expect(headCenterZ(dims, -1)).toBe(headCenterZ(dims, 0));
  });

  it('shows no neck when retracted and three nested, overlapping tubes when extended', () => {
    expect(neckTubes(dims, 0)).toEqual([]);
    const tubes = neckTubes(dims, 0.6);
    expect(tubes).toHaveLength(3);
    for (let i = 1; i < tubes.length; i++) {
      expect(tubes[i]!.radius).toBeLessThan(tubes[i - 1]!.radius);
      expect(tubes[i]!.bottom).toBeLessThan(tubes[i - 1]!.top);
    }
    expect(tubes[2]!.top).toBeGreaterThanOrEqual(0.34 + 0.6);
  });

  it('scales with another geometry', () => {
    const big = robotDimensions({ ...g, baseRadiusM: 0.3, headRadiusM: 0.12 });
    expect(big.baseRadius).toBeCloseTo(0.3);
    expect(big.head.eyeSpacing).toBeGreaterThan(dims.head.eyeSpacing);
  });
});
