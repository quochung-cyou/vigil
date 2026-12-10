import { describe, expect, it } from 'vitest';
import type { WorldFrame } from '@/data/contract';
import type { StaticWorld } from '@/data/feeds/Feed';
import { radarSceneModel } from './radarSceneModel';

const world = {
  sensors: [
    {
      id: 'robot-radar',
      kind: 'Radar60GHz',
      device: 'robot',
      mount: [0, 0, 1.1],
      axis: [1, 0, 0],
      fovDeg: [65, 53],
      rangeM: 2,
    },
    {
      id: 'ceiling-radar',
      kind: 'Radar60GHz',
      device: 'ceiling-node-1',
      mount: [0.8, 2.75, 2.38],
      axis: [0, 0, -1],
      fovDeg: [9.6, 9.6],
      rangeM: 2.6,
    },
  ],
  layout: {
    rooms: [
      {
        id: 'bedroom',
        polygon: [
          [0, 0],
          [4.5, 0],
          [4.5, 4],
          [0, 4],
        ],
      },
    ],
    furniture: [
      { id: 'bed', kind: 'Bed', position: [1.15, 2.75], yawRad: 0, sizeM: [2.05, 0.95, 0.55] },
      { id: 'sofa', kind: 'Sofa', position: [6, 0.5], yawRad: 0, sizeM: [1.9, 0.85, 0.85] },
    ],
  },
} as unknown as StaticWorld;

const frames = [
  {
    t: 0,
    people: [
      {
        id: 'r1',
        position: [1.15, 2.75],
        yawRad: Math.PI,
        supportHeightM: 0.55,
        truthState: 'LyingInBed',
      },
    ],
  },
] as unknown as WorldFrame[];

describe('radarSceneModel', () => {
  const model = radarSceneModel(world, frames, 'r1', [1, -1]);

  it('picks the ceiling radar, the bed under it and its room', () => {
    expect(model?.sensor.id).toBe('ceiling-radar');
    expect(model?.bed?.id).toBe('bed');
    expect(model?.room?.id).toBe('bedroom');
  });

  it('lands the beam on the chest and knows which end is the head', () => {
    expect(model?.target[0]).toBeCloseTo(0.8);
    expect(model?.target[2]).toBeCloseTo(0.73);
    expect(model?.beamLength).toBeCloseTo(1.65);
    expect(model?.headSign).toBe(-1);
  });

  it('floats the trace beside the bed, away from the camera', () => {
    const t = model!.trace;
    expect((t.from[1] + t.to[1]) / 2).toBeGreaterThan(2.75);
    expect(Math.abs(t.to[0] - t.from[0])).toBeCloseTo(1.3);
  });

  it('is null without a ceiling radar', () => {
    expect(radarSceneModel({ ...world, sensors: [] }, frames, 'r1', [1, 0])).toBeNull();
  });
});
