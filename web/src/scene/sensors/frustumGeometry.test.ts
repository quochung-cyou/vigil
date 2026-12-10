import { describe, expect, it } from 'vitest';
import { frustumCorners, frustumVolume, rayEnd, sensorBasis } from './frustumGeometry';

describe('sensorBasis', () => {
  it('is orthonormal for a tilted and a vertical axis', () => {
    for (const axis of [
      [-0.62, 0.55, -0.56],
      [0, 0, -1],
    ] as [number, number, number][]) {
      const { forward, right, up } = sensorBasis(axis);
      const dot = (a: number[], b: number[]) => a.reduce((s, v, i) => s + v * (b[i] ?? 0), 0);
      expect(dot(forward, right)).toBeCloseTo(0);
      expect(dot(forward, up)).toBeCloseTo(0);
      expect(dot(right, up)).toBeCloseTo(0);
      expect(Math.hypot(...right)).toBeCloseTo(1);
    }
  });
});

describe('rayEnd', () => {
  it('stops on the floor when the floor is within range', () => {
    expect(rayEnd([0, 0, 2], [0, 0, -1], 5)).toEqual({ point: [0, 0, 0], onFloor: true });
  });

  it('stops at the range otherwise', () => {
    const end = rayEnd([0, 0, 2], [1, 0, 0], 3);
    expect(end.onFloor).toBe(false);
    expect(end.point).toEqual([3, 0, 2]);
  });
});

describe('frustumCorners', () => {
  it('a downward camera sees a centred rectangle of the right size', () => {
    const corners = frustumCorners([0, 0, 2], [0, 0, -1], [90, 60], 10);
    expect(corners.every((c) => c.onFloor)).toBe(true);
    const xs = corners.map((c) => Math.abs(c.point[0]));
    const ys = corners.map((c) => Math.abs(c.point[1]));
    // tan(45°)·2 m and tan(30°)·2 m, in either orientation of the basis.
    const spans = [Math.max(...xs), Math.max(...ys)].sort((a, b) => a - b);
    expect(spans[0]).toBeCloseTo(2 * Math.tan(Math.PI / 6), 5);
    expect(spans[1]).toBeCloseTo(2, 5);
  });

  it('stops rays at the walls of the room the camera is in', () => {
    const room: [number, number][] = [
      [0, 0],
      [4.5, 0],
      [4.5, 4],
      [0, 4],
    ];
    const corners = frustumCorners([4.38, 0.12, 2.36], [-0.62, 0.55, -0.56], [102, 67], 7, room);
    for (const c of corners) {
      expect(c.point[0]).toBeGreaterThanOrEqual(-1e-6);
      expect(c.point[0]).toBeLessThanOrEqual(4.5 + 1e-6);
      expect(c.point[1]).toBeGreaterThanOrEqual(-1e-6);
      expect(c.point[1]).toBeLessThanOrEqual(4 + 1e-6);
    }
  });

  it('caps rays that would never reach the floor at the range', () => {
    const corners = frustumCorners([0, 0, 2.4], [1, 0, -0.2], [102, 67], 7);
    expect(corners.some((c) => !c.onFloor)).toBe(true);
    for (const c of corners)
      expect(Math.hypot(c.point[0], c.point[1], c.point[2] - 2.4)).toBeLessThanOrEqual(7.0001);
  });
});

describe('frustumVolume', () => {
  it('puts the lens at the origin, the farthest corner at along = 1, and maps back to the corners', () => {
    const mount: [number, number, number] = [1, 2, 2.4];
    const axis: [number, number, number] = [0.5, 0.3, -0.8];
    const corners = frustumCorners(mount, axis, [102, 67], 8).map((c) => c.point);
    const v = frustumVolume(mount, axis, corners);
    expect(v.positions.length).toBe(4 * 9);
    let maxAlong = 0;
    for (let t = 0; t < 4; t += 1) {
      expect(Array.from(v.positions.slice(t * 9, t * 9 + 3))).toEqual([0, 0, 0]);
      maxAlong = Math.max(maxAlong, v.positions[t * 9 + 4] ?? 0, v.positions[t * 9 + 7] ?? 0);
    }
    expect(maxAlong).toBeCloseTo(1, 6);
    const { right, forward, up } = v.basis;
    const [x, y, z] = [v.positions[3] ?? 0, v.positions[4] ?? 0, v.positions[5] ?? 0];
    for (let k = 0; k < 3; k += 1) {
      const back = mount[k]! + v.length * (x * right[k]! + y * forward[k]! + z * up[k]!);
      expect(back).toBeCloseTo(corners[0]![k]!, 5);
    }
  });
});
