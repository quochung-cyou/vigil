import { describe, expect, it } from 'vitest';
import type { FamilySummary } from './familySummary';
import { familyTiles, friendlyDuration } from './familyTiles';

const summary: FamilySummary = {
  coveredS: 420,
  coverage: 'episode',
  inBedS: 270,
  restingS: 263,
  asleepS: null,
  bedExits: 1,
  robotHelps: 2,
  staffVisits: 1,
  falls: 1,
  fallHelpS: 49.2,
  breathing: { minBpm: 13.4, maxBpm: 22.1 },
  endedInBed: true,
};

describe('friendlyDuration', () => {
  it('rounds like people speak', () => {
    expect(friendlyDuration(49.2)).toBe('49 s');
    expect(friendlyDuration(263)).toBe('4 min');
    expect(friendlyDuration(7 * 3600 + 10 * 60 + 20)).toBe('7 h 10 min');
    expect(friendlyDuration(2 * 3600)).toBe('2 h');
    expect(friendlyDuration(-3)).toBe('0 s');
  });
});

describe('familyTiles', () => {
  it('turns the summary into a few tiles with singular wording', () => {
    const tiles = familyTiles(summary);
    expect(tiles.map((t) => t.id)).toEqual([
      'rest',
      'walks',
      'robot',
      'staff',
      'breathing',
      'fall',
    ]);
    expect(tiles.find((t) => t.id === 'walks')?.label).toBe('Night-time walk');
    expect(tiles.find((t) => t.id === 'breathing')?.value).toBe('13–22');
    expect(tiles.find((t) => t.id === 'fall')?.value).toBe('49 s');
  });

  it("marks only the carer's response time for the timing note (audit C-09)", () => {
    const tiles = familyTiles(summary);
    expect(tiles.filter((t) => t.staffTiming).map((t) => t.id)).toEqual(['fall']);
    const waiting = familyTiles({ ...summary, fallHelpS: null }).find((t) => t.id === 'fall');
    expect(waiting?.staffTiming).toBeUndefined();
  });

  it('says help is on the way before staff arrive', () => {
    const tile = familyTiles({ ...summary, fallHelpS: null }).find((t) => t.id === 'fall');
    expect(tile).toMatchObject({ value: '…', label: 'Carer on the way' });
  });

  it('leaves out tiles with no data behind them', () => {
    const quiet = familyTiles({ ...summary, falls: 0, breathing: null, staffVisits: 2 });
    expect(quiet.map((t) => t.id)).toEqual(['rest', 'walks', 'robot', 'staff']);
    expect(quiet.find((t) => t.id === 'staff')?.label).toBe('Staff visits');
  });
});
