import { describe, expect, it } from 'vitest';
import type { DayRecording } from '@/data/contract';
import dayText from '../../../public/recordings/day.json?raw';
import { familyNight, intoWindow, nightWindow, windowLength } from './familyNight';

const day = JSON.parse(dayText) as DayRecording;

describe('night windows', () => {
  it('wrap past midnight', () => {
    const w = { startS: 21 * 3600, endS: 7 * 3600 };
    expect(windowLength(w)).toBe(10 * 3600);
    expect(intoWindow(w, 21 * 3600)).toBe(0);
    expect(intoWindow(w, 2 * 3600)).toBe(5 * 3600);
    expect(intoWindow(w, 12 * 3600)).toBeNull();
    expect(intoWindow(w, 7 * 3600)).toBeNull();
  });
});

describe('the family night from the shipped day', () => {
  it('uses the Day page definitions for every resident', () => {
    for (const r of day.residents) {
      const s = familyNight(day, r);
      const w = nightWindow(r);
      expect(s.coverage).toBe('night');
      expect(s.coveredS).toBe(windowLength(w));
      // Same fields as the Day page's sleep tiles.
      expect(s.asleepS).toBe(r.sleep.timeAsleepS);
      expect(s.bedExits).toBe(r.sleep.bedExits);
      // Staff visits: the visit records that start in the night, as on the Day page.
      const visits = day.visits.filter(
        (v) => v.residentId === r.info.id && intoWindow(w, v.startS) !== null,
      );
      expect(s.staffVisits).toBe(visits.length);
      expect(s.inBedS).toBeLessThanOrEqual(s.coveredS + 1e-6);
    }
  });

  it('reports the fall of the night it happened in', () => {
    const r = day.residents.find((x) => x.events.some((e) => e.kind === 'Fall'));
    expect(r).toBeDefined();
    if (!r) return;
    const fall = r.events.find((e) => e.kind === 'Fall');
    const s = familyNight(day, r);
    expect(intoWindow(nightWindow(r), fall?.t ?? -1)).not.toBeNull();
    expect(s.falls).toBeGreaterThan(0);
  });
});
