import { describe, expect, it } from 'vitest';
import type { LidarSpec, NavMap, RobotState, WorldFrame } from '@/data/contract';
import { latestScan, scanFrames, scanPoints } from './lidar';
import { cellIndex, decodeNavMap, occupiedFraction } from './navMap';

const spec: LidarSpec = {
  rays: 4,
  lidarAngleStepDeg: 90,
  lidarMountHeightM: 0.3,
  minRangeM: 0.05,
  rangeSigmaMm: 10,
  scanIntervalS: 1,
};

const robot = (over: Partial<RobotState> = {}): RobotState => ({
  position: [1, 2],
  yawRad: 0,
  linearSpeedMS: 0,
  neckM: 0,
  headPitchRad: 0,
  mode: 'Docked',
  light: 'Off',
  path: [],
  batteryPct: 90,
  towing: null,
  shutterOpen: false,
  ...over,
});

describe('scanPoints', () => {
  it('turns ranges into world points counter-clockwise from the heading', () => {
    const scan = scanPoints(robot({ lidar: [1000, 0, 2000, 500], yawRad: Math.PI / 2 }), spec, 3);
    expect(scan?.origin).toEqual([1, 2, 0.3]);
    expect(scan?.hits).toHaveLength(3);
    const [first, second] = scan?.hits ?? [];
    expect(first?.[0]).toBeCloseTo(1);
    expect(first?.[1]).toBeCloseTo(3);
    expect(second?.[0]).toBeCloseTo(1);
    expect(second?.[1]).toBeCloseTo(0);
    expect(scan?.misses).toHaveLength(1);
  });

  it('starts the rays at the scanner, lidarMountXM ahead on the heading', () => {
    const ahead = { ...spec, lidarMountXM: 0.135 };
    const scan = scanPoints(robot({ lidar: [1000, 0, 0, 0], yawRad: Math.PI / 2 }), ahead, 3);
    expect(scan?.origin[0]).toBeCloseTo(1);
    expect(scan?.origin[1]).toBeCloseTo(2.135);
    // Ray 0 along the heading: 1 m beyond the scanner.
    expect(scan?.hits[0]?.[1]).toBeCloseTo(3.135);
  });

  it('is null for frames without a scan', () => {
    expect(scanPoints(robot(), spec, 0)).toBeNull();
  });

  it('finds the latest scan within its age', () => {
    const frame = (t: number, lidar?: number[]) =>
      ({ t, robot: robot(lidar ? { lidar } : {}) }) as WorldFrame;
    const scans = scanFrames([
      frame(0, [1, 1, 1, 1]),
      frame(0.5),
      frame(1, [2, 2, 2, 2]),
      frame(1.5),
    ]);
    expect(scans.map((f) => f.t)).toEqual([0, 1]);
    expect(latestScan(scans, spec, 1.4)?.t).toBe(1);
    expect(latestScan(scans, spec, 9)).toBeNull();
  });
});

describe('navMap', () => {
  const map: NavMap = { origin: [0, 0], res: 0.5, w: 3, h: 2, occupancy: '3,2,1' };

  it('decodes alternating free/occupied runs', () => {
    expect(Array.from(decodeNavMap(map))).toEqual([0, 0, 0, 1, 1, 0]);
    expect(Array.from(decodeNavMap({ ...map, occupancy: '0,6' }))).toEqual([1, 1, 1, 1, 1, 1]);
    expect(occupiedFraction(decodeNavMap(map))).toBeCloseTo(2 / 6);
  });

  it('rejects maps whose runs do not cover the grid', () => {
    expect(() => decodeNavMap({ ...map, occupancy: '3,2' })).toThrow(/cover 5 cells/);
    expect(() => decodeNavMap({ ...map, occupancy: '3,x,1' })).toThrow(/not a count/);
  });

  it('maps floor points to cells', () => {
    expect(cellIndex(map, [0.2, 0.2])).toBe(0);
    expect(cellIndex(map, [1.2, 0.7])).toBe(5);
    expect(cellIndex(map, [-1, 0])).toBe(-1);
  });
});
