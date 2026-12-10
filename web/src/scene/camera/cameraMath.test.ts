import { describe, expect, it } from 'vitest';
import type { Layout } from '@/data/contract';
import {
  boxCorners,
  cameraPosition,
  centerOf,
  fitZoom,
  layoutCorners,
  preferredAzimuth,
  viewBasis,
} from './cameraMath';

const layout: Layout = {
  name: 'flat',
  ceilingHeightM: 2.4,
  rooms: [
    {
      id: 'r',
      name: 'Room',
      kind: 'Bedroom',
      floor: 'Oak',
      polygon: [
        [0, 0],
        [4, 0],
        [4, 3],
        [0, 3],
      ],
    },
  ],
  walls: [
    { id: 's', a: [0, 0], b: [4, 0], thicknessM: 0.12, heightM: 2.4 },
    { id: 'n', a: [4, 3], b: [0, 3], thicknessM: 0.12, heightM: 2.4 },
  ],
  openings: [
    { id: 'win', wallId: 's', kind: 'Window', offsetM: 1, widthM: 1, sillM: 0.8, heightM: 1.2 },
  ],
  furniture: [],
  zones: [],
};

describe('preferredAzimuth', () => {
  it('looks from the side opposite the windows', () => {
    const az = preferredAzimuth(layout);
    expect(Math.sin(az)).toBeGreaterThan(0);
  });

  it('flips when the window is on the other wall', () => {
    const north = { ...layout, openings: [{ ...layout.openings[0]!, wallId: 'n' }] };
    expect(Math.sin(preferredAzimuth(north))).toBeLessThan(0);
  });
});

describe('cameraPosition and viewBasis', () => {
  it('places the camera above the target on the azimuth side', () => {
    const p = cameraPosition([0, 0, 0], Math.PI / 4, Math.PI / 4, 10);
    expect(p[1]).toBeCloseTo(Math.sin(Math.PI / 4) * 10);
    expect(p[0]).toBeGreaterThan(0);
    expect(p[2]).toBeLessThan(0);
  });

  it('gives orthonormal right/up axes with up tilted toward scene +y', () => {
    const { right, up } = viewBasis(Math.PI / 4);
    expect(Math.hypot(...right)).toBeCloseTo(1);
    expect(Math.hypot(...up)).toBeCloseTo(1);
    expect(right[0] * up[0] + right[1] * up[1] + right[2] * up[2]).toBeCloseTo(0);
    expect(right[1]).toBeCloseTo(0);
    expect(up[1]).toBeGreaterThan(0.5);
  });
});

describe('fitZoom', () => {
  it('fits the layout into the viewport and scales with the viewport', () => {
    const corners = layoutCorners(layout);
    const basis = viewBasis(Math.PI / 4);
    const z1 = fitZoom(corners, basis, 1000, 800);
    const z2 = fitZoom(corners, basis, 2000, 1600);
    expect(z1).toBeGreaterThan(50);
    expect(z2).toBeCloseTo(z1 * 2);
  });

  it('zooms in further on a small box', () => {
    const basis = viewBasis(Math.PI / 4);
    expect(fitZoom(boxCorners([1, 1], 1, 1.5), basis, 1000, 800)).toBeGreaterThan(
      fitZoom(layoutCorners(layout), basis, 1000, 800),
    );
  });

  it('centres on the points', () => {
    expect(centerOf(boxCorners([2, 1], 1, 2))).toEqual([2, 1, -1]);
  });
});
