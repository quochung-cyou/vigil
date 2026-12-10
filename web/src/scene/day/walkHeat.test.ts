import { describe, expect, it } from 'vitest';
import type { Layout, PersonFrame, RobotState, WorldFrame } from '@/data/contract';
import { CELL_M, walkHeat } from './walkHeat';

const layout = {
  name: 'flat',
  ceilingHeightM: 2.4,
  rooms: [
    {
      id: 'bedroom',
      polygon: [
        [0, 0],
        [4, 0],
        [4, 3],
        [0, 3],
      ],
    },
  ],
  walls: [],
  openings: [],
  furniture: [],
  zones: [],
} as unknown as Layout;

const robot = { position: [0, 0], yawRad: 0 } as unknown as RobotState;
const person = (x: number, y: number, truthState: PersonFrame['truthState']): PersonFrame => ({
  id: 'r1',
  role: 'Resident',
  position: [x, y],
  yawRad: 0,
  supportHeightM: 0,
  posture: 'Walking',
  truthState,
  breathM: 0,
});
const frame = (t: number, p: PersonFrame): WorldFrame => ({
  t,
  people: [p],
  robot,
  objects: [],
  roomLight: 0,
});

describe('the walked heat map', () => {
  it('counts walked metres along the path, and nothing while still', () => {
    const frames = [
      frame(0, person(0.5, 1.5, 'Walking')),
      frame(4, person(2.5, 1.5, 'Walking')),
      frame(5, person(2.5, 1.5, 'SittingInChair')),
      frame(600, person(2.5, 1.5, 'SittingInChair')),
    ];
    const h = walkHeat(frames, layout, 'r1');
    expect(h.totalM).toBeCloseTo(2, 6);
    const sum = h.metres.reduce((a, b) => a + b, 0);
    expect(sum).toBeCloseTo(2, 4);
    const row = Math.floor(1.5 / CELL_M);
    expect(h.metres[row * h.cols + Math.floor(1.5 / CELL_M)]).toBeGreaterThan(0);
    expect(h.metres[Math.floor(2.5 / CELL_M) * h.cols]).toBe(0);
  });

  it('keeps to the given window of frame times', () => {
    const frames = [frame(0, person(0.5, 1.5, 'Walking')), frame(4, person(2.5, 1.5, 'Walking'))];
    expect(walkHeat(frames, layout, 'r1', { from: 10, to: 20 }).totalM).toBe(0);
  });
});
