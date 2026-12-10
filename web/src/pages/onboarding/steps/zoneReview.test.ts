import { describe, expect, it } from 'vitest';
import type { ZoneView } from '@/data/contract';
import {
  confirmation,
  decide,
  parsePolygon,
  polygonText,
  undecided,
  type Decisions,
} from './zoneReview';

const zone = (id: string): ZoneView => ({
  id,
  kind: 'ApartmentExit',
  label: 'Apartment exit',
  polygon: [
    [0, 0],
    [0.9, 0],
    [0.9, 0.5],
  ],
  confirmed: false,
});

const zones = [zone('a'), zone('b'), zone('c')];

describe('the map review: every zone is decided, none by default', () => {
  it('starts with nothing decided and confirms nothing until every zone is', () => {
    const none: Decisions = new Map();
    expect(undecided(zones, none).map((z) => z.id)).toEqual(['a', 'b', 'c']);
    expect(confirmation(zones, none)).toBeNull();
    const two = decide(decide(none, 'a', 'keep'), 'b', 'reject');
    expect(undecided(zones, two).map((z) => z.id)).toEqual(['c']);
    expect(confirmation(zones, two)).toBeNull();
    const all = decide(two, 'c', 'keep');
    expect(confirmation(zones, all)).toEqual({ zoneIds: ['a', 'c'], rejectedZoneIds: ['b'] });
    // A corrected shape is undecided again.
    expect(confirmation(zones, decide(all, 'c', null))).toBeNull();
    expect(none.size).toBe(0);
  });

  it('confirms a map with no zones with two empty lists', () => {
    expect(confirmation([], new Map())).toEqual({ zoneIds: [], rejectedZoneIds: [] });
  });
});

describe('a zone’s corners, typed', () => {
  it('reads one point per line and writes them back', () => {
    expect(parsePolygon('0, 1\n0.5 1\n\n 0.5, 2.6 \n0;2.6')).toEqual([
      [0, 1],
      [0.5, 1],
      [0.5, 2.6],
      [0, 2.6],
    ]);
    const p: [number, number][] = [
      [1, 0],
      [1.9, 0],
      [1.9, 0.5],
    ];
    expect(parsePolygon(polygonText(p))).toEqual(p);
  });

  it('says what is wrong instead of guessing', () => {
    expect(parsePolygon('0, 0\n1, 0')).toMatch(/at least 3 points/);
    expect(parsePolygon('0, 0\n1\n1, 1')).toMatch(/Line 2/);
    expect(parsePolygon('0, 0\n1, x\n1, 1')).toMatch(/Line 2/);
    expect(parsePolygon('0, 0\n1, 1, 2\n1, 1')).toMatch(/Line 2/);
    expect(parsePolygon('0, 0\n1e999, 1\n1, 1')).toMatch(/Line 2/);
  });
});
