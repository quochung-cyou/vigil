import { describe, expect, it } from 'vitest';
import { crossClockSlackS, gridIndexAtOrBefore } from './ticks';

/** The World's tick i as a file holds it: `i as f32 * 0.01` (vigil-wing sim.rs, WingSim::run). */
const tick = (i: number) => Math.fround(i * Math.fround(0.01));

describe('crossClockSlackS', () => {
  it('is vigil-core cross_clock_slack_s: 0.5 ms plus two float32 spacings', () => {
    expect(crossClockSlackS(1080)).toBe(0.5e-3 + 2 * 2 ** -13);
    expect(crossClockSlackS(-1080)).toBe(0.5e-3 + 2 * 2 ** -13);
    expect(crossClockSlackS(104_400)).toBe(0.5e-3 + 2 * 2 ** -7);
  });

  it('covers every 0.1 s tick of an 18 min night against its decimal', () => {
    for (let k = 0; k <= 10_800; k++) {
      const decimal = k / 10;
      expect(Math.abs(tick(10 * k) - decimal)).toBeLessThanOrEqual(crossClockSlackS(decimal));
    }
  });
});

describe('gridIndexAtOrBefore', () => {
  it("holds a tick's own frame when the tick reads under its grid time", () => {
    // Tick 16910 reads 169.09999 in the files. In a clip from 159.1 s at 10 fps it is frame 100.
    expect(tick(16_910)).toBeLessThan(169.1);
    expect(gridIndexAtOrBefore(tick(16_910), 159.1, 10)).toBe(100);
    // ... and a tick that reads over its grid time is that frame too.
    expect(tick(16_980)).toBeGreaterThan(169.8);
    expect(gridIndexAtOrBefore(tick(16_980), 159.1, 10)).toBe(107);
  });

  it('never reaches the next frame for a time between frames', () => {
    expect(gridIndexAtOrBefore(169.098, 159.1, 10)).toBe(99);
    expect(gridIndexAtOrBefore(169.15, 159.1, 10)).toBe(100);
  });
});
