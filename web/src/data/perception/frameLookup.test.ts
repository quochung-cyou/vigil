import { describe, expect, it } from 'vitest';
import { frameIndexAtOrBefore } from './frameLookup';

/** The World's tick i as a file holds it: `i as f32 * 0.01` (vigil-wing sim.rs, WingSim::run). */
const tick = (i: number) => Math.fround(i * Math.fround(0.01));

describe('frameIndexAtOrBefore', () => {
  it('holds a frame whose float32 tick reads over its video-grid time by more than 1 ms', () => {
    // 5 Hz frames are every 20th tick. A tick reads over its decimal by more
    // than 1 ms only past 32768 s (it rounds within a spacing of i/100 − i·2.2e-10),
    // so a long run's frames are searched for the first that does.
    let i = 1_638_400;
    while (i < 10_440_000 && tick(i) - i / 100 <= 1e-3) i += 20;
    expect(i).toBeGreaterThan(3_276_800);
    expect(i).toBeLessThan(10_440_000);
    const frames = [{ t: tick(i - 20) }, { t: tick(i) }];
    expect(frameIndexAtOrBefore(frames, i / 100)).toBe(1);
  });

  it('never reaches the next 5 Hz frame', () => {
    const frames = [{ t: tick(20_000) }, { t: tick(20_020) }];
    expect(frameIndexAtOrBefore(frames, 200.199)).toBe(0);
  });
});
