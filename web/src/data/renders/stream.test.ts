import { describe, expect, it } from 'vitest';
import { clipAt, clipWindows, parseStream, streamFrameTime, STREAM_FORMAT } from './streamManifest';

const video = (file: string, size: [number, number], bytes: number) => ({
  file,
  bytes,
  sha256: '00',
  size,
  crf: 30,
  vmaf: 93.4,
});

const stream = {
  format: STREAM_FORMAT,
  generator: 'vigil-optics 0.1.0',
  recording: 'night_bed_exit',
  recordingSha256: 'ab12',
  fps: 10,
  recordingT0: 0,
  recordingTEnd: 419.9,
  width: 2304,
  height: 1296,
  quality: { metric: 'VMAF', threshold: 93, crfRange: [18, 45] },
  clips: [
    {
      id: 'episode-a1-2p1',
      purpose: 'episode',
      episodes: [{ apartmentId: 'a1', id: 2, piece: 1, pieces: 2 }],
      firstFrame: 1200,
      t0: 120,
      frameCount: 300,
      durationS: 30,
      channels: { ir: video('episode-a1-2p1/ir.mp4', [1280, 720], 900_000) },
    },
    {
      id: 'episode-a1-2p2',
      purpose: 'episode',
      episodes: [{ apartmentId: 'a1', id: 2, piece: 2, pieces: 2 }],
      firstFrame: 3000,
      t0: 300,
      frameCount: 400,
      durationS: 40,
      channels: { ir: video('episode-a1-2p2/ir.mp4', [1280, 720], 600_000) },
    },
    {
      id: 'episode-a1-1',
      purpose: 'episode',
      episodes: [{ apartmentId: 'a1', id: 1, piece: 1, pieces: 1 }],
      firstFrame: 433,
      t0: 43.3,
      frameCount: 168,
      durationS: 16.8,
      channels: {
        ir: video('episode-a1-1/ir.mp4', [1280, 720], 500_000),
        seg: video('episode-a1-1/seg.mp4', [960, 540], 100_000),
      },
    },
  ],
};

describe('parseStream', () => {
  it('reads the clips in time order with their videos', () => {
    const m = parseStream(stream);
    expect(m).toMatchObject({ fps: 10, width: 2304, height: 1296, quality: { threshold: 93 } });
    expect(m.clips.map((c) => c.id)).toEqual(['episode-a1-1', 'episode-a1-2p1', 'episode-a1-2p2']);
    expect(m.clips[0]?.channels.seg).toMatchObject({ width: 960, height: 540, vmaf: 93.4 });
    expect(m.clips[0]?.episodes).toEqual([{ apartmentId: 'a1', id: 1, piece: 1, pieces: 1 }]);
  });

  it('rejects other formats, empty clip lists and clips without videos', () => {
    expect(() => parseStream({ ...stream, format: 'vigil-stream/1' })).toThrow(
      /expected vigil-stream\/2/,
    );
    expect(() => parseStream({ ...stream, clips: [] })).toThrow(/no clips/);
    expect(() => parseStream({ ...stream, clips: [{ ...stream.clips[0], channels: {} }] })).toThrow(
      /no videos/,
    );
    expect(() => parseStream({ ...stream, fps: 0 })).toThrow(/fps must be positive/);
  });
});

describe('clipAt', () => {
  const m = parseStream(stream);
  it('finds the clip covering t, and nothing between clips', () => {
    expect(clipAt(m, 50)?.clipId).toBe('episode-a1-1');
    expect(clipAt(m, 60.1)).toBeNull();
    expect(clipAt(m, 120)?.clipId).toBe('episode-a1-2p1');
    expect(clipAt(m, 150)).toBeNull();
  });

  it('can require a channel, and sizes the view by its IR video', () => {
    expect(clipAt(m, 130, 'seg')).toBeNull();
    const v = clipAt(m, 50, 'seg')!;
    expect(v).toMatchObject({
      t0: 43.3,
      frameCount: 168,
      width: 1280,
      height: 720,
      bytes: 600_000,
    });
    expect(v.channels).toEqual({ ir: 'episode-a1-1/ir.mp4', seg: 'episode-a1-1/seg.mp4' });
  });
});

describe('streamFrameTime', () => {
  const v = clipAt(parseStream(stream), 120)!;
  it('is the frame captured at or before t, clamped to the clip', () => {
    expect(streamFrameTime(v, 120)).toBe(120);
    expect(streamFrameTime(v, 120.19)).toBeCloseTo(120.1, 9);
    expect(streamFrameTime(v, 0)).toBe(120);
    expect(streamFrameTime(v, 1e6)).toBeCloseTo(120 + 299 / 10, 9);
  });
});

describe('clipWindows', () => {
  it('lists the windows in time order and marks the gap inside a long episode', () => {
    expect(clipWindows(parseStream(stream))).toEqual([
      { clipId: 'episode-a1-1', t0: 43.3, t1: 43.3 + 16.8, gapAfter: false },
      { clipId: 'episode-a1-2p1', t0: 120, t1: 150, gapAfter: true },
      { clipId: 'episode-a1-2p2', t0: 300, t1: 340, gapAfter: false },
    ]);
  });
});
