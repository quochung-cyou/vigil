import { describe, expect, it } from 'vitest';
import {
  advanceClock,
  clampToRange,
  LAG_ENGAGE_S,
  LAG_OFF_TICKS,
  LAG_ON_TICKS,
  MAX_REAL_STEP_S,
  nextLag,
  NOT_LAGGING,
  startPlayback,
  stepCapped,
  type ClockState,
  type LagState,
} from './clock';

const range = { start: 0, end: 100 };
const playing: ClockState = { t: 10, playing: true, speed: 4, loop: false };

describe('advanceClock', () => {
  it('moves playback time by real time × speed', () => {
    expect(advanceClock(playing, range, 0.1).t).toBeCloseTo(10.4);
  });

  it('does nothing while paused', () => {
    const paused = { ...playing, playing: false };
    expect(advanceClock(paused, range, 1)).toBe(paused);
  });

  it('caps long real-time steps (background tabs)', () => {
    expect(advanceClock(playing, range, 30).t).toBeCloseTo(10 + MAX_REAL_STEP_S * 4);
  });

  it('stops on the last instant without loop', () => {
    const next = advanceClock({ ...playing, t: 99.9 }, range, 0.1);
    expect(next.t).toBe(100);
    expect(next.playing).toBe(false);
  });

  it('wraps to the start with loop', () => {
    const next = advanceClock({ ...playing, t: 99.9, loop: true }, range, 0.1);
    expect(next.t).toBeCloseTo(0.3);
    expect(next.playing).toBe(true);
  });

  it('stops on an empty range', () => {
    const next = advanceClock(playing, { start: 5, end: 5 }, 0.1);
    expect(next).toMatchObject({ t: 5, playing: false });
  });
});

describe('startPlayback / clampToRange', () => {
  it('rewinds when started at the end', () => {
    expect(startPlayback({ ...playing, playing: false, t: 100 }, range)).toMatchObject({
      t: 0,
      playing: true,
    });
    expect(startPlayback({ ...playing, playing: false, t: 50 }, range).t).toBe(50);
  });

  it('clamps and rejects non-finite times', () => {
    expect(clampToRange(-5, range)).toBe(0);
    expect(clampToRange(500, range)).toBe(100);
    expect(clampToRange(Number.NaN, range)).toBe(0);
  });
});

describe('the lagging clock (a page drawing under 4 frames/s)', () => {
  const steps = (capped: boolean[]): LagState[] => {
    let s = NOT_LAGGING;
    return capped.map((c) => (s = nextLag(s, c)));
  };

  it('caps a step exactly when it is longer than MAX_REAL_STEP_S, while playing', () => {
    expect(stepCapped(playing, MAX_REAL_STEP_S)).toBe(false);
    expect(stepCapped(playing, MAX_REAL_STEP_S + 1e-6)).toBe(true);
    expect(stepCapped(playing, 1 / 60)).toBe(false);
    expect(stepCapped({ ...playing, playing: false }, 1)).toBe(false);
  });

  it('engages after 2 capped steps, which is about half a second at 4 frames/s', () => {
    expect(LAG_ON_TICKS).toBe(2);
    expect(LAG_ON_TICKS * MAX_REAL_STEP_S).toBeLessThanOrEqual(LAG_ENGAGE_S);
    expect(steps([true, true]).map((s) => s.lagging)).toEqual([false, true]);
  });

  it('never trips on one long frame (a GC pause, a tab coming back)', () => {
    expect(steps([false, true, false, false, true, false]).some((s) => s.lagging)).toBe(false);
  });

  it('clears after 2 uncapped steps, and one fast frame in a slow run does not flap it', () => {
    expect(LAG_OFF_TICKS).toBe(2);
    const run = steps([true, true, false, true, true, false, false]).map((s) => s.lagging);
    expect(run).toEqual([false, true, true, true, true, true, false]);
  });
});
