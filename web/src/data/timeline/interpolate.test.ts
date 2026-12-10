import { describe, expect, it } from 'vitest';
import type { PersonFrame, RobotState, WorldFrame } from '@/data/contract';
import { interpolateFrame, interpolatePerson, interpolateRobot } from './interpolate';
import { sampleFrames } from './sampleFrames';

function person(over: Partial<PersonFrame> = {}): PersonFrame {
  return {
    id: 'r1',
    role: 'Resident',
    position: [1, 1],
    yawRad: 0,
    supportHeightM: 0.55,
    posture: 'Lying',
    truthState: 'LyingInBed',
    breathM: 0,
    ...over,
  };
}

function robot(over: Partial<RobotState> = {}): RobotState {
  return {
    position: [0, 0],
    yawRad: 0,
    linearSpeedMS: 0,
    neckM: 0,
    headPitchRad: 0,
    mode: 'Docked',
    light: 'Off',
    path: [],
    batteryPct: 100,
    towing: null,
    shutterOpen: false,
    ...over,
  };
}

function frame(t: number, over: Partial<WorldFrame> = {}): WorldFrame {
  return { t, people: [person()], robot: robot(), objects: [], roomLight: 0, ...over };
}

describe('interpolatePerson', () => {
  it('lerps position, support height and breathing', () => {
    const a = person({ position: [0, 0], supportHeightM: 0.5, breathM: 0 });
    const b = person({ position: [0.4, 0.2], supportHeightM: 0.3, breathM: 0.004 });
    const p = interpolatePerson(a, b, 0.25);
    expect(p.position[0]).toBeCloseTo(0.1);
    expect(p.position[1]).toBeCloseTo(0.05);
    expect(p.supportHeightM).toBeCloseTo(0.45);
    expect(p.breathM).toBeCloseTo(0.001);
  });

  it('turns along the shortest arc across ±π', () => {
    const a = person({ yawRad: Math.PI - 0.1 });
    const b = person({ yawRad: -Math.PI + 0.1 });
    const mid = interpolatePerson(a, b, 0.5);
    expect(Math.abs(mid.yawRad)).toBeCloseTo(Math.PI, 6);
  });

  it('steps enums: posture and state hold the earlier value', () => {
    const a = person({ posture: 'Lying', truthState: 'LyingInBed' });
    const b = person({ posture: 'Sitting', truthState: 'SittingOnBedEdge' });
    const p = interpolatePerson(a, b, 0.9);
    expect(p.posture).toBe('Lying');
    expect(p.truthState).toBe('LyingInBed');
  });

  it('does not blend a jump larger than the teleport distance', () => {
    const a = person({ position: [0, 0] });
    expect(interpolatePerson(a, person({ position: [3, 0] }), 0.5).position).toEqual([0, 0]);
  });
});

describe('interpolateRobot', () => {
  it('lerps the continuous fields and steps mode, light, path and shutter', () => {
    const a = robot({ neckM: 0, headPitchRad: 0, batteryPct: 80, mode: 'Docked', light: 'Off' });
    const b = robot({
      position: [1, 0],
      neckM: 0.7,
      headPitchRad: -0.4,
      batteryPct: 79,
      mode: 'Navigating',
      light: 'AmberPath',
      path: [[2, 2]],
      shutterOpen: true,
    });
    const r = interpolateRobot(a, b, 0.5);
    expect(r.position[0]).toBeCloseTo(0.5);
    expect(r.neckM).toBeCloseTo(0.35);
    expect(r.headPitchRad).toBeCloseTo(-0.2);
    expect(r.batteryPct).toBeCloseTo(79.5);
    expect(r.mode).toBe('Docked');
    expect(r.light).toBe('Off');
    expect(r.path).toEqual([]);
    expect(r.shutterOpen).toBe(false);
  });
});

describe('interpolateFrame', () => {
  it('returns the end frames themselves at alpha 0 and 1', () => {
    const a = frame(0);
    const b = frame(0.1);
    expect(interpolateFrame(a, b, 0)).toBe(a);
    expect(interpolateFrame(a, b, 1)).toBe(b);
  });

  it('blends people and objects by id and keeps ones missing in the next frame', () => {
    const a = frame(0, {
      people: [person({ id: 'r1', position: [0, 0] }), person({ id: 's1', role: 'Staff' })],
      objects: [{ id: 'walker', position: [0, 0], yawRad: 0 }],
      roomLight: 0,
    });
    const b = frame(0.1, {
      people: [person({ id: 'r1', position: [0.2, 0] })],
      objects: [{ id: 'walker', position: [0.1, 0], yawRad: 0 }],
      roomLight: 1,
    });
    const f = interpolateFrame(a, b, 0.5);
    expect(f.t).toBeCloseTo(0.05);
    expect(f.people).toHaveLength(2);
    expect(f.people[0]?.position[0]).toBeCloseTo(0.1);
    expect(f.people[1]?.id).toBe('s1');
    expect(f.objects[0]?.position[0]).toBeCloseTo(0.05);
    expect(f.roomLight).toBeCloseTo(0.5);
  });

  it('lerps a door angle by id, and a frame without doors stays without', () => {
    const a = frame(0, { doors: [{ id: 'door-bath', openRad: Math.PI / 2 }] });
    const b = frame(0.1, { doors: [{ id: 'door-bath', openRad: 0 }] });
    expect(interpolateFrame(a, b, 0.25).doors?.[0]?.openRad).toBeCloseTo((3 * Math.PI) / 8);
    expect(interpolateFrame(frame(0), frame(0.1), 0.5).doors).toBeUndefined();
  });
});

describe('sampleFrames', () => {
  const frames = [0, 0.1, 0.2].map((t, i) =>
    frame(t, { people: [person({ position: [i * 0.1, 0] })] }),
  );

  it('interpolates between the bracketing frames', () => {
    expect(sampleFrames(frames, 0.15)?.people[0]?.position[0]).toBeCloseTo(0.15);
  });

  it('clamps outside the range and is null without frames', () => {
    expect(sampleFrames(frames, -1)).toBe(frames[0]);
    expect(sampleFrames(frames, 10)).toBe(frames[2]);
    expect(sampleFrames([], 1)).toBeNull();
  });
});
