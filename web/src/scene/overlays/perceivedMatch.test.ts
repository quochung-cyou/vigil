import { describe, expect, it } from 'vitest';
import type { PersonFrame } from '@/data/contract';
import { matchTruth } from './perceivedMatch';

const person = (id: string, role: PersonFrame['role'], x: number, y: number) =>
  ({ id, role, position: [x, y] }) as PersonFrame;

describe('matchTruth', () => {
  const people = [
    person('r', 'Resident', 1, 1),
    person('a', 'Staff', 3, 1),
    person('b', 'Staff', 1.2, 1),
  ];

  it('pairs a perceived resident with the resident, even when staff stand closer', () => {
    expect(matchTruth(people, 'Resident', 1.2, 1)?.id).toBe('r');
  });

  it('pairs perceived staff with the nearest person who is not the resident', () => {
    expect(matchTruth(people, 'Staff', 1, 1)?.id).toBe('b');
    expect(matchTruth(people, 'Staff', 2.9, 1)?.id).toBe('a');
  });

  it('is null when nobody of that group is there', () => {
    expect(matchTruth([person('r', 'Resident', 0, 0)], 'Staff', 0, 0)).toBeNull();
    expect(matchTruth([], 'Resident', 0, 0)).toBeNull();
  });
});
