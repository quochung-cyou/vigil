import { describe, expect, it } from 'vitest';
import {
  advanceClock,
  MAX_REAL_STEP_S,
  nextLag,
  NOT_LAGGING,
  stepCapped,
  type ClockState as Clock,
} from '@/data/timeline/clock';
import { driftTolerance } from './followMode';
import { syncStep, type StreamTiming, type SyncAction } from './videoSync';

/**
 * The page's two loops, frame by frame, with no browser:
 * - usePlaybackLoop ticks the clock (advanceClock and nextLag, as playbackStore.tick does);
 * - SyncedVideo applies syncStep to a model <video>. Between frames the video's time advances by
 *   playbackRate × real time while it plays, and a seek lands at once.
 */
const s: StreamTiming = { t0: 0, durationS: 1080, fps: 10 };
const range = { start: 0, end: 1080 };
const HALF_FRAME_S = 0.5 / s.fps;

interface Run {
  actions: SyncAction[];
  seeks: number;
  holds: number;
  lagSeen: boolean;
  /** Worst gap, s, between the panel's video and the frame the scene shows, just before each draw. */
  worstBetween: number;
  /** Worst gap, s, between the panel's video and the clock just after each draw's sync. */
  worstAtDraw: number;
}

function run(frameS: number[], speed: number, lagAware: boolean, skip = 0): Run {
  let clock: Clock = { t: 100, playing: true, speed, loop: false };
  let lag = NOT_LAGGING;
  const v = { time: 100, paused: true, rate: 1 };
  let now = 0;
  let lastSeek = -1e9;
  const r: Run = {
    actions: [],
    seeks: 0,
    holds: 0,
    lagSeen: false,
    worstBetween: 0,
    worstAtDraw: 0,
  };
  frameS.forEach((dt, i) => {
    if (!v.paused) v.time = Math.min(s.durationS, v.time + v.rate * dt);
    now += dt * 1000;
    // Until this frame draws, the scene shows the previous clock time.
    if (i >= skip) r.worstBetween = Math.max(r.worstBetween, Math.abs(v.time - (clock.t - s.t0)));
    const capped = stepCapped(clock, dt);
    clock = advanceClock(clock, range, dt);
    lag = nextLag(lag, capped);
    r.lagSeen ||= lag.lagging;
    const a = syncStep(
      { t: clock.t, playing: clock.playing, speed, lagging: lagAware ? lag.lagging : false },
      { time: v.time, paused: v.paused, seeking: false },
      s,
      now,
      lastSeek,
    );
    r.actions.push(a);
    if (a.pause) v.paused = true;
    if (a.rate !== null) v.rate = a.rate;
    if (a.seekTo !== null) {
      v.time = a.seekTo;
      lastSeek = now;
      r.seeks += 1;
    }
    if (a.play) v.paused = false;
    if (a.mode === 'hold') r.holds += 1;
    if (i >= skip) r.worstAtDraw = Math.max(r.worstAtDraw, Math.abs(v.time - (clock.t - s.t0)));
  });
  return r;
}

const frames = (fps: number, seconds: number) =>
  Array.from({ length: Math.round(fps * seconds) }, () => 1 / fps);

describe('a page drawing under 4 frames/s (the clock lags real time)', () => {
  for (const fps of [2, 1]) {
    for (const speed of [1, 4, 16]) {
      it(`keeps the panel on the scene's frame at ${fps} frames/s, ${speed}×`, () => {
        // Skip the first 3 draws: 2 capped steps engage lagging, and the third holds.
        const fixed = run(frames(fps, 30), speed, true, 3);
        expect(fixed.lagSeen).toBe(true);
        expect(fixed.worstBetween).toBeLessThanOrEqual(HALF_FRAME_S + 1e-9);
        expect(fixed.worstAtDraw).toBeLessThanOrEqual(HALF_FRAME_S + 1e-9);
      });

      it(`(before the fix, at ${fps} frames/s, ${speed}×, the video ran ahead past the re-seek tolerance)`, () => {
        const before = run(frames(fps, 30), speed, false, 3);
        // The video gains speed × (1/fps − MAX_REAL_STEP_S) s on the clock every frame: 4× at 2 frames/s
        // is 1 s per frame, and the scene shows the old frame all the while.
        expect(before.worstBetween).toBeGreaterThanOrEqual(
          speed * (1 / fps - MAX_REAL_STEP_S) - 1e-9,
        );
        expect(before.worstBetween).toBeGreaterThan(driftTolerance(speed, s.fps));
      });
    }
  }
});

describe('a page drawing at 4 frames/s or faster: no change', () => {
  for (const fps of [60, 5]) {
    for (const speed of [1, 4, 16]) {
      it(`syncs exactly as before at ${fps} frames/s, ${speed}×`, () => {
        const now = run(frames(fps, 10), speed, true);
        const before = run(frames(fps, 10), speed, false);
        expect(now.lagSeen).toBe(false);
        expect(now.actions).toEqual(before.actions);
      });
    }
  }

  for (const speed of [1, 4, 16]) {
    it(`takes one 400 ms frame in a 60 frames/s run with at most one re-seek and no hold, ${speed}×`, () => {
      const hitch = [...frames(60, 5), 0.4, ...frames(60, 5)];
      const now = run(hitch, speed, true);
      const before = run(hitch, speed, false);
      expect(now.lagSeen).toBe(false);
      expect(now.holds).toBe(0);
      expect(now.seeks).toBeLessThanOrEqual(1);
      expect(now.actions).toEqual(before.actions);
    });
  }
});
