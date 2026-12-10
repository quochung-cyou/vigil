import { describe, expect, it } from 'vitest';
import { PLAYBACK_SPEEDS } from '@/data/timeline/clock';
import {
  clampRate,
  driftTolerance,
  follows,
  followTarget,
  holdTarget,
  MAX_RATE,
  SEEK_THROTTLE_MS,
  syncStep,
  type StreamTiming,
} from './videoSync';

const s: StreamTiming = { t0: 0, durationS: 420, fps: 5 };
const video = (time: number, paused = false, seeking = false) => ({ time, paused, seeking });

describe('follow mode (playing at a video-playable speed)', () => {
  it('plays at the clock speed and leaves a small drift alone', () => {
    const a = syncStep({ t: 100, playing: true, speed: 4 }, video(100.1, true), s, 0, 0);
    expect(a).toEqual({ mode: 'follow', play: true, pause: false, rate: 4, seekTo: null });
  });

  it('re-seeks when the video drifts beyond the tolerance', () => {
    const a = syncStep({ t: 100, playing: true, speed: 4 }, video(99.5), s, 0, 0);
    expect(a.seekTo).toBe(100);
    expect(a.play).toBe(false);
  });

  it('never stacks a seek on one in flight', () => {
    const a = syncStep({ t: 100, playing: true, speed: 4 }, video(90, false, true), s, 0, 0);
    expect(a.seekTo).toBeNull();
  });

  it('follows a loop wrap with one seek', () => {
    const a = syncStep({ t: 0.3, playing: true, speed: 4 }, video(419.7), s, 0, 0);
    expect(a.seekTo).toBeCloseTo(0.3, 9);
  });

  it('allows more drift at high speed, where the clock moves fast between screen frames', () => {
    expect(driftTolerance(1, 5)).toBe(0.25);
    expect(driftTolerance(16, 5)).toBeCloseTo(32 / 60, 9);
    const a = syncStep({ t: 100, playing: true, speed: 16 }, video(100.4), s, 0, 0);
    expect(a.seekTo).toBeNull();
  });

  it('clamps the rate to what a video plays', () => {
    expect(clampRate(0.1)).toBe(0.25);
    expect(clampRate(64)).toBe(MAX_RATE);
  });
});

describe('hold mode (paused, scrubbing, too fast, outside the stream)', () => {
  it('pauses and shows the frame captured at or before t', () => {
    const a = syncStep({ t: 137.3, playing: false, speed: 4 }, video(80), s, 1000, 0);
    expect(a).toMatchObject({ mode: 'hold', pause: true, play: false, rate: null });
    expect(a.seekTo).toBeCloseTo(137.3, 9); // frame 686 (137.2 s) at its middle, 137.3 s
    expect(holdTarget(137.3, s)).toBeCloseTo(137.3, 9);
    expect(holdTarget(137.19, s)).toBeCloseTo(137.1, 9);
  });

  it("holds a clicked event's own frame though its tick reads under the grid", () => {
    // An event at tick 16910 reads 169.09999 (f32); the clip from 159.1 s at
    // 10 fps rendered that tick as frame 100, whose middle is 10.05 s of video.
    const clip: StreamTiming = { t0: 159.1, durationS: 30, fps: 10 };
    const t = Math.fround(16_910 * Math.fround(0.01));
    expect(t).toBeLessThan(169.1);
    expect(holdTarget(t, clip)).toBeCloseTo(10.05, 9);
  });

  it('does not seek when already on that frame', () => {
    const a = syncStep({ t: 137.25, playing: false, speed: 4 }, video(137.3, true), s, 1000, 0);
    expect(a.seekTo).toBeNull();
    expect(a.pause).toBe(false);
  });

  it('throttles seeks while scrubbing', () => {
    const clock = { t: 50, playing: false, speed: 4 };
    expect(
      syncStep(clock, video(10, true), s, 1000, 1000 - SEEK_THROTTLE_MS + 1).seekTo,
    ).toBeNull();
    expect(syncStep(clock, video(10, true), s, 1000, 1000 - SEEK_THROTTLE_MS).seekTo).toBeCloseTo(
      50.1,
      9,
    );
  });

  it('follows exactly at the speeds follows() names (what camera_check plays)', () => {
    for (const speed of PLAYBACK_SPEEDS) {
      const a = syncStep({ t: 100, playing: true, speed }, video(100), s, 1000, 0);
      expect(a.mode).toBe(follows(speed) ? 'follow' : 'hold');
    }
    expect(PLAYBACK_SPEEDS.filter(follows)).toEqual([1, 4, 16]);
  });

  it('holds the clock’s frame while the clock lags, at every followed speed', () => {
    for (const speed of [1, 4, 16]) {
      const a = syncStep(
        { t: 200.04, playing: true, speed, lagging: true },
        video(150),
        s,
        1000,
        0,
      );
      expect(a.mode).toBe('hold');
      expect(a.pause).toBe(true);
      expect(a.play).toBe(false);
      expect(a.seekTo).toBeCloseTo(holdTarget(200.04, s), 9);
    }
  });

  it('holds instead of playing at 64×, faster than a video plays', () => {
    const a = syncStep({ t: 200, playing: true, speed: 64 }, video(150), s, 1000, 0);
    expect(a.mode).toBe('hold');
    expect(a.seekTo).toBeCloseTo(200.1, 9);
  });

  it('holds the last frame past the end and the first before the start', () => {
    const late = syncStep({ t: 500, playing: true, speed: 4 }, video(0, true), s, 1000, 0);
    expect(late.mode).toBe('hold');
    expect(late.seekTo).toBeCloseTo(419.9, 9);
    const t0 = { ...s, t0: 10 };
    const early = syncStep({ t: 5, playing: false, speed: 1 }, video(3, true), t0, 1000, 0);
    expect(early.seekTo).toBeCloseTo(0.1, 9);
  });
});

describe('followTarget', () => {
  it('is t − t0 inside the stream', () => {
    expect(followTarget(12.34, { ...s, t0: 2 })).toBeCloseTo(10.34, 9);
    expect(followTarget(-1, s)).toBe(0);
  });
});
