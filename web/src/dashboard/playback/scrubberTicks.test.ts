import { describe, expect, it } from 'vitest';
import { drawnTicks, falseTickNear, type Tick } from './scrubberTicks';

function tick(key: string, left: number, falseAlert: boolean): Tick {
  return { key, left, color: 'red', title: key, major: true, falseAlert };
}

/** A 600 px track: 1 % of it is 6 px, the default radius. */
const WIDTH = 600;

describe('falseTickNear', () => {
  it('finds the false tick the point is on, within the radius', () => {
    const ticks = [tick('true', 27, false), tick('false', 27.1, true)];
    expect(falseTickNear(ticks, 0.271, WIDTH)?.key).toBe('false');
    // 5.4 px away, inside the 6 px radius; the true tick nearer to the point does not count.
    expect(falseTickNear(ticks, 0.262, WIDTH)?.key).toBe('false');
  });

  it('misses a point just outside the radius', () => {
    const ticks = [tick('false', 27.1, true)];
    // 6.6 px away.
    expect(falseTickNear(ticks, 0.26, WIDTH)).toBeNull();
    expect(falseTickNear(ticks, 0.26, WIDTH, 7)?.key).toBe('false');
  });

  it('of two false ticks in reach, takes the nearer', () => {
    const ticks = [tick('a', 50, true), tick('b', 51, true)];
    expect(falseTickNear(ticks, 0.506, WIDTH)?.key).toBe('b');
    expect(falseTickNear(ticks, 0.504, WIDTH)?.key).toBe('a');
  });

  it('finds none without a false tick, or before the track has a width', () => {
    expect(falseTickNear([tick('true', 27.1, false)], 0.271, WIDTH)).toBeNull();
    expect(falseTickNear([], 0.5, WIDTH)).toBeNull();
    expect(falseTickNear([tick('false', 27.1, true)], 0.271, 0)).toBeNull();
  });
});

describe('drawnTicks', () => {
  it('draws false ticks closer than a tick is wide as one, its bubble naming each (#259)', () => {
    // 0.6 px and 5.4 px from the first on a 600 px track, on its pixels; the last 11.4 px from it.
    const ticks = [
      tick('a', 50, true),
      tick('b', 50.1, true),
      tick('c', 50.9, true),
      tick('d', 51.9, true),
    ];
    const drawn = drawnTicks(ticks, WIDTH);
    expect(drawn.map((t) => [t.key, t.left, t.title])).toEqual([
      ['a', 50, 'a\nb\nc'],
      ['d', 51.9, 'd'],
    ]);
    // Each one's reason opens where its tick was drawn.
    expect(falseTickNear(drawn, 0.501, WIDTH)?.title).toBe('a\nb\nc');
  });

  it('keeps the other ticks, and every tick before the track has a width', () => {
    const ticks = [tick('a', 50, true), tick('true', 50.05, false), tick('b', 50.1, true)];
    expect(drawnTicks(ticks, WIDTH).map((t) => t.key)).toEqual(['a', 'true']);
    expect(drawnTicks(ticks, 0)).toEqual(ticks);
    // Apart on a wider track: 0.1 % of 6000 px is 6 px.
    expect(drawnTicks([tick('a', 50, true), tick('b', 50.1, true)], 6000)).toHaveLength(2);
  });
});
