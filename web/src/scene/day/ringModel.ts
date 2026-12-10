/**
 * The 24-hour ring drawn around the model: clock time → angle (a clock face
 * seen from above: midnight at the top, clockwise), and the resident's day
 * merged into activity arcs. Pure.
 */
import type { PersonState, StateSpan } from '@/data/contract';
import { DAY_S } from '@/data/day/daySelectors';

/** Activity categories shown on the ring (few, so colour stays readable). */
export type Activity = 'asleep' | 'inBed' | 'seated' | 'moving' | 'bathroom' | 'floor' | 'away';

export const ACTIVITY_OF: Record<PersonState, Activity> = {
  LyingInBed: 'inBed',
  SittingInBed: 'inBed',
  SittingOnBedEdge: 'moving',
  SittingInChair: 'seated',
  SittingInWheelchair: 'seated',
  Standing: 'moving',
  WalkingWithAid: 'moving',
  Walking: 'moving',
  Kneeling: 'floor',
  SittingOnFloor: 'floor',
  LyingOnFloor: 'floor',
  OutOfView: 'away',
  InBathroom: 'bathroom',
  InCommonArea: 'away',
};

export const ACTIVITY_LABEL: Record<Activity, string> = {
  asleep: 'Asleep',
  inBed: 'In bed, awake',
  seated: 'In a chair',
  moving: 'Up and about',
  bathroom: 'Bathroom',
  floor: 'On the floor',
  away: 'Common areas',
};

/**
 * World-frame angle (radians, CCW from +x) of a clock time on a clockwise
 * dial whose midnight points along world angle `midnight` (default north).
 */
export function clockAngle(clockS: number, midnight = Math.PI / 2): number {
  return midnight - (clockS / DAY_S) * Math.PI * 2;
}

/** Inverse of clockAngle: the clock time at a world angle. */
export function angleClock(angle: number, midnight = Math.PI / 2): number {
  const turns = (midnight - angle) / (Math.PI * 2);
  return (((turns % 1) + 1) % 1) * DAY_S;
}

/** Midnight direction that puts 00:00 at the top of the screen for a camera azimuth. */
export function midnightForCamera(cameraAzimuth: number): number {
  return cameraAzimuth + Math.PI;
}

export interface Arc {
  activity: Activity;
  startS: number;
  endS: number;
}

export function activityOf(span: StateSpan): Activity {
  const a = ACTIVITY_OF[span.state];
  return a === 'inBed' && span.asleep ? 'asleep' : a;
}

/**
 * Activities a carer must never lose to smoothing: the floor (a fall), the
 * bathroom (night visits, long stays) and leaving the apartment. A span of
 * one of these is always its own arc, however short, and never absorbs a
 * neighbour.
 */
export const PROTECTED_ACTIVITIES: ReadonlySet<Activity> = new Set(['floor', 'bathroom', 'away']);

export function isProtected(activity: Activity): boolean {
  return PROTECTED_ACTIVITIES.has(activity);
}

/**
 * Merge consecutive spans of the same activity. A span shorter than `minS`
 * whose activity is not protected is folded into the previous arc when that
 * arc is not protected either (a brief sit-up inside a night's sleep);
 * protected spans always keep their own arc, so a 60 s fall is never drawn
 * as sleep.
 */
export function dayArcs(timeline: readonly StateSpan[], minS = 120): Arc[] {
  const arcs: Arc[] = [];
  for (const span of timeline) {
    const activity = activityOf(span);
    const prev = arcs[arcs.length - 1];
    if (prev && prev.activity === activity) {
      prev.endS = span.endS;
      continue;
    }
    const short = span.endS - span.startS < minS;
    if (prev && short && !isProtected(activity) && !isProtected(prev.activity)) {
      prev.endS = span.endS;
      continue;
    }
    arcs.push({ activity, startS: span.startS, endS: span.endS });
  }
  return arcs;
}

/** The arc at a day-clock time, if any (the ring's hover label). */
export function arcAt(arcs: readonly Arc[], clockS: number): Arc | null {
  return arcs.find((a) => clockS >= a.startS && clockS < a.endS) ?? null;
}

/**
 * Minimum drawn length of a protected arc [D]: 15 min is 3.75° of the dial
 * and about 1 % of the day bar, the smallest mark that stays visible at
 * the page's sizes.
 */
export const MIN_PROTECTED_DRAW_S = 900;

/**
 * The interval to draw for an arc: its true interval, widened about its
 * centre to at least `minDrawS` when the activity is protected, so a 63 s
 * fall stays visible on a 24 h dial (the label and tooltip keep the true
 * times). Unprotected arcs are drawn as they are.
 */
export function drawnInterval(arc: Arc, minDrawS: number): { startS: number; endS: number } {
  const len = arc.endS - arc.startS;
  if (!isProtected(arc.activity) || len >= minDrawS) return { startS: arc.startS, endS: arc.endS };
  const mid = (arc.startS + arc.endS) / 2;
  return {
    startS: Math.max(0, mid - minDrawS / 2),
    endS: Math.min(DAY_S, mid + minDrawS / 2),
  };
}
