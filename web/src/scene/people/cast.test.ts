import { describe, expect, it } from 'vitest';
import type { WorldFrame } from '@/data/contract';
import { castKey, castOf, parseCastKey } from './cast';

function frame(people: { id: string; role: string }[]): WorldFrame {
  return { people } as unknown as WorldFrame;
}

describe('castOf', () => {
  it('lists everyone who appears in any frame, once, sorted by id', () => {
    const frames = [
      frame([{ id: 'resident-1', role: 'Resident' }]),
      frame([
        { id: 'staff-1', role: 'Staff' },
        { id: 'resident-1', role: 'Resident' },
      ]),
      frame([]),
    ];
    expect(castOf(frames)).toEqual([
      { id: 'resident-1', role: 'Resident' },
      { id: 'staff-1', role: 'Staff' },
    ]);
  });

  it('is empty without frames', () => {
    expect(castOf([])).toEqual([]);
  });
});

describe('castKey', () => {
  it('round-trips', () => {
    const cast = castOf([
      frame([
        { id: 'b', role: 'Staff' },
        { id: 'a', role: 'Resident' },
      ]),
    ]);
    expect(parseCastKey(castKey(cast))).toEqual(cast);
    expect(parseCastKey('')).toEqual([]);
  });
});
