import { describe, expect, it } from 'vitest';
import { parseUrlPlayback } from './urlPlayback';

describe('parseUrlPlayback', () => {
  it('reads a full deep link', () => {
    const p = parseUrlPlayback(
      new URLSearchParams('t=137.5&speed=16&paused=1&view=bedside&hide=zones,bogus&quality=medium'),
    );
    expect(p).toEqual({
      t: 137.5,
      speed: 16,
      paused: true,
      view: 'bedside',
      hide: ['zones'],
      still: false,
      quality: 'medium',
    });
  });

  it('ignores invalid values', () => {
    const p = parseUrlPlayback(new URLSearchParams('t=soon&speed=3&view=drone&quality=ultra'));
    expect(p).toEqual({
      t: null,
      speed: null,
      paused: false,
      view: null,
      hide: [],
      still: false,
      quality: null,
    });
  });
});
