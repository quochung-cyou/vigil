import { describe, expect, it } from 'vitest';
import type { DayRecording } from '@/data/contract';
import dayText from '../../../public/recordings/day.json?raw';
import { activityOf } from '@/scene/day/ringModel';
import { intoWindow, nightWindow } from './familyNight';
import { nightRibbon } from './nightRibbon';

const day = JSON.parse(dayText) as DayRecording;

describe('the family night ribbon over the shipped day', () => {
  it('covers each resident’s night end to end, in order, without gaps', () => {
    for (const r of day.residents) {
      const { pieces } = nightRibbon(day, r);
      expect(pieces.length).toBeGreaterThan(0);
      expect(pieces[0]?.from).toBeCloseTo(0, 6);
      expect(pieces[pieces.length - 1]?.to).toBeCloseTo(1, 6);
      for (let i = 1; i < pieces.length; i++)
        expect(pieces[i]?.from).toBeCloseTo(pieces[i - 1]?.to ?? -1, 6);
    }
  });

  it('shows every time on the floor in the night as a floor piece, and a fall pin', () => {
    for (const r of day.residents) {
      const w = nightWindow(r);
      const floor = r.timeline.filter(
        (s) => activityOf(s) === 'floor' && intoWindow(w, s.startS) !== null,
      );
      const ribbon = nightRibbon(day, r);
      if (floor.length) expect(ribbon.pieces.some((p) => p.activity === 'floor')).toBe(true);
      const falls = r.events.filter((e) => e.kind === 'Fall' && intoWindow(w, e.t) !== null);
      expect(ribbon.pins.filter((p) => p.kind === 'fall')).toHaveLength(falls.length);
    }
  });

  it('pins every staff visit of the night', () => {
    for (const r of day.residents) {
      const w = nightWindow(r);
      const visits = day.visits.filter(
        (v) => v.residentId === r.info.id && intoWindow(w, v.startS) !== null,
      );
      expect(nightRibbon(day, r).pins.filter((p) => p.kind === 'visit')).toHaveLength(
        visits.length,
      );
    }
  });
});
