import { describe, expect, it } from 'vitest';
import type { Furniture, FurnitureKind, Layout } from '@/data/contract';
import { rotate2 } from '@/lib/geometry2d';
import { inferOrientation } from './orientation';

/** The recorded apartment's bedroom and bathroom walls and a few items, as in the simulator. */
const layout: Layout = {
  name: 'flat',
  ceilingHeightM: 2.4,
  rooms: [
    {
      id: 'bed',
      name: 'Bedroom',
      kind: 'Bedroom',
      floor: 'Oak',
      polygon: [
        [0, 0],
        [4.5, 0],
        [4.5, 4.72],
        [0, 4.72],
      ],
    },
    {
      id: 'bath',
      name: 'Bath',
      kind: 'Bathroom',
      floor: 'Tile',
      polygon: [
        [4.5, 2.2],
        [7.12, 2.2],
        [7.12, 4.72],
        [4.5, 4.72],
      ],
    },
    {
      id: 'liv',
      name: 'Living',
      kind: 'Living',
      floor: 'Oak',
      polygon: [
        [4.5, 0],
        [8.5, 0],
        [8.5, 2.2],
        [4.5, 2.2],
      ],
    },
  ],
  walls: [
    { id: 's', a: [0, 0], b: [8.5, 0], thicknessM: 0.12, heightM: 2.4 },
    { id: 'n', a: [7.12, 4.72], b: [0, 4.72], thicknessM: 0.12, heightM: 2.4 },
    { id: 'w', a: [0, 4.72], b: [0, 0], thicknessM: 0.12, heightM: 2.4 },
    { id: 'be', a: [4.5, 0], b: [4.5, 4.72], thicknessM: 0.12, heightM: 2.4 },
    { id: 'bas', a: [4.5, 2.2], b: [7.12, 2.2], thicknessM: 0.12, heightM: 2.4 },
    { id: 'bae', a: [7.12, 2.2], b: [7.12, 4.72], thicknessM: 0.12, heightM: 2.4 },
  ],
  openings: [],
  furniture: [
    {
      id: 'table',
      kind: 'Table',
      position: [7.5, 1.5],
      yawRad: 0,
      sizeM: [0.9, 0.9, 0.75],
      movable: false,
    },
  ],
  zones: [],
};

const item = (
  kind: FurnitureKind,
  position: [number, number],
  yawRad: number,
  sizeM: [number, number, number],
): Furniture => ({
  id: kind,
  kind,
  position,
  yawRad,
  sizeM,
  movable: kind === 'Walker',
});

/** Front direction in the world frame, rounded. */
function worldFront(f: Furniture): [number, number] {
  const o = inferOrientation(f, layout);
  const w = rotate2(o.front, f.yawRad);
  return [Math.round(w[0]) + 0, Math.round(w[1]) + 0];
}

describe('inferOrientation', () => {
  it('puts the bed head against the nearest wall along its long axis', () => {
    const bed = item('Bed', [1.15, 2.75], 0, [2.05, 0.95, 0.55]);
    expect(worldFront(bed)).toEqual([1, 0]);
    expect(inferOrientation(bed, layout)).toMatchObject({ width: 0.95, depth: 2.05 });
  });

  it('turns a toilet and a sink away from the wall they stand against, whatever their yaw', () => {
    // The en-suite's WC with its back to the bedroom's wall, and its basin on the en-suite's south wall.
    expect(worldFront(item('Toilet', [4.985, 2.96], -Math.PI / 2, [0.4, 0.65, 0.8]))).toEqual([1, 0]);
    expect(worldFront(item('Sink', [5.735, 2.47], 0, [0.55, 0.42, 0.73]))).toEqual([0, 1]);
  });

  it('faces a sofa and a wardrobe into the room', () => {
    expect(worldFront(item('Sofa', [6.4, 0.5], 0, [1.9, 0.85, 0.85]))).toEqual([0, 1]);
    expect(worldFront(item('Wardrobe', [3.0, 4.385], 0, [1, 0.55, 2]))).toEqual([0, -1]);
  });

  it('turns a dining chair toward its table', () => {
    expect(worldFront(item('DiningChair', [7.5, 0.85], Math.PI / 2, [0.45, 0.45, 0.9]))).toEqual([
      0, 1,
    ]);
  });

  it('turns a free-standing armchair toward the room centre', () => {
    const chair = item('Armchair', [3.75, 0.75], (3 * Math.PI) / 4, [0.8, 0.8, 0.95]);
    const o = inferOrientation(chair, layout);
    const w = rotate2(o.front, chair.yawRad);
    expect(w[0]).toBeLessThan(0);
    expect(w[1]).toBeGreaterThan(0);
  });

  it('uses the heading for the walker', () => {
    expect(
      inferOrientation(item('Walker', [2.85, 1.15], 0.3, [0.6, 0.55, 0.85]), layout).front,
    ).toEqual([1, 0]);
  });

  it('maps the canonical front (−y) onto the inferred front', () => {
    const o = inferOrientation(item('Sofa', [6.4, 0.5], 0, [1.9, 0.85, 0.85]), layout);
    const f = rotate2([0, -1], o.canonicalYaw);
    expect(f[0]).toBeCloseTo(o.front[0]);
    expect(f[1]).toBeCloseTo(o.front[1]);
  });
});
