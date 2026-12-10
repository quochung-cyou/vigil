/**
 * Lookups over a DayRecording at a wall-clock time (seconds after local
 * midnight), plus the presentation-only daylight curve used for lighting.
 */
import type {
  DayRecording,
  ResidentDay,
  RobotActivity,
  StateSpan,
  Visit,
} from '@/data/contract';
import { smoothstep } from '@/lib/math';

export const DAY_S = 86_400;

/** The span covering `clockS` (spans are ascending and cover the day), or null. */
export function spanAt(timeline: readonly StateSpan[], clockS: number): StateSpan | null {
  let lo = 0;
  let hi = timeline.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    const s = timeline[mid] as StateSpan;
    if (clockS < s.startS) hi = mid - 1;
    else if (clockS >= s.endS) lo = mid + 1;
    else return s;
  }
  return null;
}

export function activityAt(robot: readonly RobotActivity[], clockS: number): RobotActivity | null {
  return robot.find((a) => clockS >= a.startS && clockS < a.endS) ?? null;
}

export function visitsAt(visits: readonly Visit[], clockS: number, residentId?: string): Visit[] {
  return visits.filter(
    (v) =>
      clockS >= v.startS &&
      clockS < v.endS &&
      (residentId === undefined || v.residentId === residentId),
  );
}

export function residentById(day: DayRecording, id: string): ResidentDay | null {
  return day.residents.find((r) => r.info.id === id) ?? null;
}

/** Seconds since the span began (how long the current state has lasted). */
export function timeInSpan(span: StateSpan, clockS: number): number {
  return Math.max(0, clockS - span.startS);
}

/** How long the current state has lasted, honest at the day's start. */
export interface StateDuration {
  seconds: number;
  /**
   * The state began before the recorded day and the file does not say when
   * (no `carriedInS`): `seconds` then only counts from the day's start.
   */
  sinceBeforeStart: boolean;
}

/**
 * How long `span` has lasted at `clockS`. The first span of the day adds the
 * time it had already lasted before the day began (`carriedInS`, from the
 * run before 00:00), so "asleep since 22:37" reads 3 h 28 min at 02:05, not
 * 2 h 05 min counted from midnight (audit A-18). Without that field the
 * duration is flagged as starting before the day.
 */
export function stateDuration(
  resident: ResidentDay,
  span: StateSpan,
  clockS: number,
  dayStartS: number,
): StateDuration {
  const inDay = timeInSpan(span, clockS);
  if (span.startS > dayStartS) return { seconds: inDay, sinceBeforeStart: false };
  if (resident.carriedInS === undefined) return { seconds: inDay, sinceBeforeStart: true };
  return { seconds: inDay + resident.carriedInS, sinceBeforeStart: false };
}

/**
 * Presentation daylight 0 (night) … 1 (midday) from the clock: a smooth
 * dawn around 06:00–08:00 and dusk around 18:00–20:30. Used for lighting
 * only; it is not data.
 */
export function daylight(clockS: number): number {
  const h = (((clockS % DAY_S) + DAY_S) % DAY_S) / 3600;
  return smoothstep(6, 8, h) * (1 - smoothstep(18, 20.5, h));
}

/** Sun (or moon) angle along its arc: 0 at 06:00 rising in the east, π at 18:00 setting in the west. */
export function sunAngle(clockS: number): number {
  const h = (((clockS % DAY_S) + DAY_S) % DAY_S) / 3600;
  return ((h - 6) / 12) * Math.PI;
}
