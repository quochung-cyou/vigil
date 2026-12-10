import { describe, expect, it } from 'vitest';
import type { RobotVideo } from '@/data/contract';
import { frameAt, maxGapS, parseRobotStream, videoTimeOf } from './robotStream';

const vid = (frameT: number[], fps = 5): RobotVideo => ({
  file: 'd.mp4',
  sha256: 'x',
  width: 424,
  height: 240,
  fps,
  frameT,
  description: '',
});

const manifest = {
  format: 'vigil-robot-stream/1',
  recording: 'night_bed_exit',
  recordingSha256: 'abc',
  depthPeriodS: 0.2,
  depthRangeM: [0.105, 4],
  depth: vid([63.4, 63.6, 63.8]),
  silhouette: vid([63.4, 63.6, 63.8]),
  head: null,
  cloud: 'night_bed_exit_cloud_robot-depth.json',
  notes: ['n'],
};

describe('robot stream', () => {
  it('finds the frame of a time and shows nothing in a gap', () => {
    const v = vid([10, 10.2, 10.4, 30]);
    expect(frameAt(v, 9.9, maxGapS(v))).toBeNull();
    expect(frameAt(v, 10, maxGapS(v))).toBe(0);
    expect(frameAt(v, 10.3, maxGapS(v))).toBe(1);
    expect(frameAt(v, 10.8, maxGapS(v))).toBeNull();
    expect(frameAt(v, 30.1, maxGapS(v))).toBe(3);
    expect(videoTimeOf(v, 3)).toBeCloseTo(0.7);
  });

  it('finds a frame whose float32 tick reads over the asked time', () => {
    // Frames are World ticks, `i as f32 * 0.01`; one reads over its decimal by
    // more than 0.1 ms past 4096 s. The time asked is that decimal.
    const tick = (i: number) => Math.fround(i * Math.fround(0.01));
    let i = 409_600;
    while (i < 10_440_000 && tick(i) - i / 100 <= 1e-4) i += 10;
    expect(i).toBeLessThan(10_440_000);
    const v = vid([tick(i - 10), tick(i)]);
    expect(frameAt(v, i / 100, maxGapS(v))).toBe(1);
  });

  it('parses a manifest and refuses broken ones', () => {
    const m = parseRobotStream(manifest);
    expect(m.depth?.frameT).toHaveLength(3);
    expect(m.head).toBeNull();
    expect(() => parseRobotStream({ ...manifest, format: 'x' })).toThrow(/format/);
    expect(() =>
      parseRobotStream({ ...manifest, depth: { ...manifest.depth, file: '../x.mp4' } }),
    ).toThrow(/file name/);
    expect(() => parseRobotStream({ ...manifest, depth: vid([2, 1]) })).toThrow(/time order/);
  });
});
