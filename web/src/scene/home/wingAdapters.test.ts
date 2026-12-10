import { describe, expect, it } from 'vitest';
import type { Layout, WingFrame, WingPerson, WingRecording, WingRobot } from '@/data/contract';
import {
  emptyPersonFrame,
  emptyRobotPose,
  walkerOf,
  wingCast,
  withoutMovables,
  writePersonFrame,
  writeRobotPose,
  writeTrail,
} from './wingAdapters';

function person(id: string, x: number): WingPerson {
  return {
    id,
    role: id.startsWith('staff') ? 'Staff' : 'Resident',
    apartmentId: null,
    position: [x, 2],
    yawRad: 0.5,
    posture: 'Walking',
    supportHeightM: 0,
    truthState: 'Walking',
    perceivedState: null,
  };
}

const frames: WingFrame[] = [0, 0.5, 1, 1.5, 2].map((t) => ({
  t,
  people: t === 1 ? [] : [person('staff-1', t * 2)],
  robots: [],
  objects: [],
}));

describe('wingCast', () => {
  it('lists everyone in any frame once, sorted', () => {
    const wing = {
      frames: [
        { t: 0, people: [person('staff-1', 0)], robots: [], objects: [] },
        { t: 1, people: [person('resident-1', 0), person('staff-1', 1)], robots: [], objects: [] },
      ],
    } as unknown as WingRecording;
    expect(wingCast(wing)).toEqual([
      { id: 'resident-1', role: 'Resident' },
      { id: 'staff-1', role: 'Staff' },
    ]);
  });
});

describe('person and robot adapters', () => {
  it('fill a reused person frame without inventing chest motion', () => {
    const out = emptyPersonFrame('resident-1', 'Resident');
    const same = writePersonFrame(person('resident-1', 3), out);
    expect(same).toBe(out);
    expect(out).toMatchObject({ position: [3, 2], yawRad: 0.5, posture: 'Walking' });
    expect(out.breathM).toBe(0);
  });

  it('fill a reused robot pose, head level and shutter closed', () => {
    const r = {
      position: [1, 2],
      yawRad: 1,
      neckM: 0.3,
      light: 'Attention',
    } as unknown as WingRobot;
    const out = emptyRobotPose();
    expect(writeRobotPose(r, out)).toBe(out);
    expect(out).toEqual({
      position: [1, 2],
      yawRad: 1,
      neckM: 0.3,
      headPitchRad: 0,
      light: 'Attention',
      shutterOpen: false,
    });
  });
});

describe('walkers', () => {
  const layout = {
    furniture: [
      { id: 'apt-1/walker', kind: 'Walker', movable: true },
      { id: 'apt-2/walker', kind: 'Walker', movable: true },
      { id: 'apt-1/bed', kind: 'Bed', movable: false },
    ],
  } as unknown as Layout;

  it("finds each apartment's walking aid and leaves movables out of the static layout", () => {
    expect(walkerOf(layout, 'apt-2')?.id).toBe('apt-2/walker');
    expect(walkerOf(layout, 'apt-9')).toBeNull();
    expect(withoutMovables(layout).furniture.map((f) => f.id)).toEqual(['apt-1/bed']);
  });
});

describe('writeTrail', () => {
  it('writes the recent positions they were in, then now, in scene coordinates', () => {
    const out = new Float32Array(30);
    const n = writeTrail(frames, 'staff-1', 2, 1.5, [4.5, 2], 0.03, out);
    // Frames at 0.5 and 1.5 (absent from 1.0), then now. Scene: (x, lift, -y).
    expect(n).toBe(3);
    expect([...out.slice(0, 9)].map((v) => Number(v.toFixed(3)))).toEqual([
      1, 0.03, -2, 3, 0.03, -2, 4.5, 0.03, -2,
    ]);
  });

  it('keeps the newest points when the buffer is short', () => {
    const out = new Float32Array(6);
    expect(writeTrail(frames, 'staff-1', 2, 10, [9, 2], 0, out)).toBe(2);
    expect(out[0]).toBeCloseTo(3);
    expect(out[3]).toBeCloseTo(9);
  });
});
