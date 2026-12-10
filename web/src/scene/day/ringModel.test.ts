import { describe, expect, it } from 'vitest';
import type { DayRecording, StateSpan } from '@/data/contract';
import dayText from '../../../public/recordings/day.json?raw';
import {
  activityOf,
  angleClock,
  clockAngle,
  dayArcs,
  drawnInterval,
  midnightForCamera,
} from './ringModel';

const span = (
  startS: number,
  endS: number,
  state: StateSpan['state'],
  asleep = false,
): StateSpan => ({
  startS,
  endS,
  state,
  asleep,
  room: 'bedroom',
});

describe('clockAngle', () => {
  it('puts midnight at the top and runs clockwise', () => {
    expect(clockAngle(0)).toBeCloseTo(Math.PI / 2);
    expect(Math.cos(clockAngle(6 * 3600))).toBeCloseTo(1);
    expect(Math.sin(clockAngle(12 * 3600))).toBeCloseTo(-1);
    expect(Math.cos(clockAngle(18 * 3600))).toBeCloseTo(-1);
  });

  it('rotates the dial and inverts', () => {
    const midnight = midnightForCamera(Math.PI / 4);
    expect(clockAngle(0, midnight)).toBeCloseTo((5 * Math.PI) / 4);
    for (const c of [0, 3600, 43200, 80000])
      expect(angleClock(clockAngle(c, midnight), midnight)).toBeCloseTo(c, 3);
  });
});

describe('dayArcs', () => {
  it('distinguishes sleep from lying awake and merges short spans', () => {
    expect(activityOf(span(0, 1, 'LyingInBed', true))).toBe('asleep');
    expect(activityOf(span(0, 1, 'LyingInBed'))).toBe('inBed');
    const arcs = dayArcs([
      span(0, 7000, 'LyingInBed', true),
      span(7000, 7030, 'SittingOnBedEdge'),
      span(7030, 9000, 'LyingInBed', true),
      span(9000, 20000, 'SittingInChair'),
      span(20000, 20500, 'InBathroom'),
    ]);
    expect(arcs).toEqual([
      { activity: 'asleep', startS: 0, endS: 9000 },
      { activity: 'seated', startS: 9000, endS: 20000 },
      { activity: 'bathroom', startS: 20000, endS: 20500 },
    ]);
  });

  it('never folds a fall, a bathroom visit or an absence into sleep', () => {
    const arcs = dayArcs([
      span(0, 7800, 'LyingInBed', true),
      span(7800, 7860, 'WalkingWithAid'),
      span(7860, 7920, 'InBathroom'),
      span(7920, 7980, 'LyingOnFloor'),
      span(7980, 7990, 'SittingOnFloor'),
      span(7990, 8000, 'Standing'),
      span(8000, 20000, 'LyingInBed', true),
    ]);
    // The 60 s walk to the bathroom is below the resolution and joins the
    // sleep before it; standing up after the fall cannot join the floor arc
    // (protected) and stays its own short arc.
    expect(arcs.map((a) => a.activity)).toEqual([
      'asleep',
      'bathroom',
      'floor',
      'moving',
      'asleep',
    ]);
    expect(arcs[2]).toEqual({ activity: 'floor', startS: 7920, endS: 7990 });
  });

  it('widens only protected arcs for drawing, about their centre', () => {
    const fall = { activity: 'floor' as const, startS: 1000, endS: 1060 };
    expect(drawnInterval(fall, 600)).toEqual({ startS: 730, endS: 1330 });
    const sit = { activity: 'moving' as const, startS: 1000, endS: 1060 };
    expect(drawnInterval(sit, 600)).toEqual({ startS: 1000, endS: 1060 });
  });
});

describe('the shipped day', () => {
  const day = JSON.parse(dayText) as DayRecording;

  it('draws every span on the floor as a floor arc', () => {
    for (const r of day.residents) {
      const arcs = dayArcs(r.timeline);
      for (const s of r.timeline.filter((x) => activityOf(x) === 'floor')) {
        const covering = arcs.find((a) => a.startS <= s.startS && a.endS >= s.endS);
        expect(covering?.activity, `${r.info.id} floor ${s.startS}-${s.endS}`).toBe('floor');
      }
    }
  });

  it('draws every bathroom visit as a bathroom arc', () => {
    for (const r of day.residents) {
      const arcs = dayArcs(r.timeline);
      for (const s of r.timeline.filter((x) => x.state === 'InBathroom')) {
        const covering = arcs.find((a) => a.startS <= s.startS && a.endS >= s.endS);
        expect(covering?.activity, `${r.info.id} bathroom ${s.startS}`).toBe('bathroom');
      }
    }
  });
});
