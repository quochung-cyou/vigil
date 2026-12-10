import { describe, expect, it } from 'vitest';
import {
  angularPitchRad,
  cloudFrameAt,
  decodeClassIntensity,
  maxFramePoints,
  parsePointCloudManifest,
  pointCloudProblems,
  POINT_RECORD_BYTES,
  recordWorld,
  type PointCloudManifest,
} from './cloudFormat';

/** Records as vigil-contract's PointRecord::encode writes them. */
function encode(points: { q: [number, number, number]; cls: number; intensity: number }[]) {
  const buf = new ArrayBuffer(points.length * POINT_RECORD_BYTES);
  const view = new DataView(buf);
  points.forEach((p, i) => {
    const o = i * POINT_RECORD_BYTES;
    view.setInt16(o, p.q[0], true);
    view.setInt16(o + 2, p.q[1], true);
    view.setInt16(o + 4, p.q[2], true);
    view.setUint8(o + 6, p.cls);
    view.setUint8(o + 7, p.intensity);
  });
  return buf;
}

function manifest(over: Partial<PointCloudManifest> = {}): PointCloudManifest {
  return {
    format: 'vigil-pointcloud/1',
    sensorId: 'robot-depth',
    sensorPart: 'Intel RealSense D435',
    source: 'test',
    recording: 'night_bed_exit',
    recordingSha256: 'ab',
    payload: 'x.bin',
    payloadSha256: 'cd',
    payloadBytes: 3 * POINT_RECORD_BYTES,
    unitM: 0.001,
    origin: [1, 2, 0],
    classNames: ['other', 'floor', 'obstacle', 'person'],
    intensity: 'left-imager IR, 8-bit',
    frames: [
      { t: 0, offset: 0, count: 2, sensorPosition: [0, 0, 0.3], sensorAxis: [1, 0, 0] },
      { t: 0.2, offset: 2, count: 1, sensorPosition: [0, 0, 0.3], sensorAxis: [1, 0, 0] },
    ],
    ...over,
  };
}

const payload = encode([
  { q: [1000, -500, 250], cls: 3, intensity: 200 },
  { q: [-32768, 32767, 0], cls: 1, intensity: 0 },
  { q: [0, 0, 1700], cls: 2, intensity: 255 },
]);

describe('point cloud format', () => {
  it('parses a manifest and rejects a wrong format', () => {
    const m = parsePointCloudManifest(JSON.parse(JSON.stringify(manifest())));
    expect(m.frames).toHaveLength(2);
    expect(() => parsePointCloudManifest({ ...manifest(), format: 'x/2' })).toThrow(/format/);
    expect(() => parsePointCloudManifest({ ...manifest(), unitM: 0 })).toThrow(/unitM/);
  });

  it('decodes records to world coordinates as the writer encodes them', () => {
    const m = manifest();
    const r = recordWorld(m, payload, 0);
    expect(r.p[0]).toBeCloseTo(2, 6);
    expect(r.p[1]).toBeCloseTo(1.5, 6);
    expect(r.p[2]).toBeCloseTo(0.25, 6);
    expect(r.cls).toBe(3);
    expect(r.intensity).toBe(200);
    expect(recordWorld(m, payload, 1).p[0]).toBeCloseTo(1 - 32.768, 6);
  });

  it('undoes the class/intensity packing exactly, as the shader does', () => {
    const view = new DataView(payload);
    for (let i = 0; i < 3; i += 1) {
      const packed = view.getInt16(i * POINT_RECORD_BYTES + 6, true);
      const r = recordWorld(manifest(), payload, i);
      expect(decodeClassIntensity(packed)).toEqual({ cls: r.cls, intensity: r.intensity });
    }
  });

  it('finds no problem in a consistent pair and names each kind of problem', () => {
    expect(pointCloudProblems(manifest(), payload)).toEqual([]);
    expect(pointCloudProblems(manifest({ payloadBytes: 8 }), payload)[0]).toMatch(/payloadBytes/);
    const past = manifest({
      frames: [{ t: 0, offset: 2, count: 5, sensorPosition: [0, 0, 0], sensorAxis: [1, 0, 0] }],
    });
    expect(pointCloudProblems(past, payload).join()).toMatch(/past the 3/);
    const order = manifest({
      frames: [
        { t: 1, offset: 0, count: 1, sensorPosition: [0, 0, 0], sensorAxis: [1, 0, 0] },
        { t: 0.5, offset: 1, count: 1, sensorPosition: [0, 0, 0], sensorAxis: [1, 0, 0] },
      ],
    });
    expect(pointCloudProblems(order, payload).join()).toMatch(/before the previous/);
    expect(pointCloudProblems(manifest({ classNames: ['a', 'b'] }), payload).join()).toMatch(
      /class 3/,
    );
  });

  it('looks up the frame at or before a time, and sizes the GPU buffer', () => {
    const m = manifest();
    expect(cloudFrameAt(m, -0.1)).toBe(-1);
    expect(cloudFrameAt(m, 0.1)).toBe(0);
    expect(cloudFrameAt(m, 0.2)).toBe(1);
    expect(maxFramePoints(m)).toBe(2);
  });

  it('spreads the field of view over the points of a frame', () => {
    // 90° × 60° over 10,000 points: √(π/2 · π/3 / 1e4) ≈ 0.01283 rad.
    expect(angularPitchRad([90, 60], 10000)).toBeCloseTo(0.012826, 5);
    expect(angularPitchRad([90, 60], 0)).toBe(0);
  });
});
