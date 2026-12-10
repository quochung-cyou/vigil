import { describe, expect, it } from 'vitest';
import {
  bracket,
  countAtOrBefore,
  countBefore,
  indexAtOrBefore,
  isSortedByTime,
  sliceByTime,
} from './frameIndex';

const items = [0, 0.1, 0.2, 0.2, 0.5, 1.0].map((t) => ({ t }));

describe('countAtOrBefore / countBefore', () => {
  it('counts items at or before a time, including equal keys', () => {
    expect(countAtOrBefore(items, -1)).toBe(0);
    expect(countAtOrBefore(items, 0)).toBe(1);
    expect(countAtOrBefore(items, 0.2)).toBe(4);
    expect(countAtOrBefore(items, 0.3)).toBe(4);
    expect(countAtOrBefore(items, 5)).toBe(6);
  });

  it('counts items strictly before a time', () => {
    expect(countBefore(items, 0)).toBe(0);
    expect(countBefore(items, 0.2)).toBe(2);
    expect(countBefore(items, 1.0)).toBe(5);
  });

  it('handles empty input', () => {
    expect(countAtOrBefore([], 1)).toBe(0);
    expect(indexAtOrBefore([], 1)).toBe(-1);
  });
});

describe('indexAtOrBefore', () => {
  it('returns the last index with t <= time', () => {
    expect(indexAtOrBefore(items, 0.15)).toBe(1);
    expect(indexAtOrBefore(items, 0.2)).toBe(3);
    expect(indexAtOrBefore(items, -0.01)).toBe(-1);
  });

  it('agrees with a linear scan on many random queries', () => {
    const frames = Array.from({ length: 500 }, (_, i) => ({ t: i * 0.1 + (i % 7) * 0.001 }));
    for (let k = 0; k < 1000; k++) {
      const q = (k * 7.919) % 52;
      let expected = -1;
      frames.forEach((f, i) => {
        if (f.t <= q) expected = i;
      });
      expect(indexAtOrBefore(frames, q)).toBe(expected);
    }
  });
});

describe('bracket', () => {
  it('finds the surrounding frames and the blend factor', () => {
    const b = bracket(items, 0.35);
    expect(b).toEqual({ i0: 3, i1: 4, alpha: expect.closeTo(0.5, 9) as number });
  });

  it('clamps before the first and after the last frame', () => {
    expect(bracket(items, -3)).toEqual({ i0: 0, i1: 0, alpha: 0 });
    expect(bracket(items, 9)).toEqual({ i0: 5, i1: 5, alpha: 0 });
  });

  it('is exact on a frame time', () => {
    expect(bracket(items, 0.5)).toEqual({ i0: 4, i1: 5, alpha: 0 });
  });

  it('returns null for no frames', () => {
    expect(bracket([], 0)).toBeNull();
  });
});

describe('sliceByTime / isSortedByTime', () => {
  it('slices an inclusive time window', () => {
    expect(sliceByTime(items, 0.1, 0.5).map((i) => i.t)).toEqual([0.1, 0.2, 0.2, 0.5]);
  });

  it('detects order', () => {
    expect(isSortedByTime(items)).toBe(true);
    expect(isSortedByTime([{ t: 1 }, { t: 0 }])).toBe(false);
  });
});
