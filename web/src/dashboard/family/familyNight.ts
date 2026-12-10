/**
 * The family summary of one resident's night from the day file: one period
 * (the night window of the resident's sleep summary, which may wrap past
 * midnight) and the same definition per label as the Day page (audit A-10):
 * - asleep, out of bed and breathing come from the day file's sleep summary
 *   and the samples taken while asleep;
 * - staff visits are the visit records (scheduled care and alarm
 *   responses) that start in the window, as on the Day page;
 * - robot help is the robot's Responding activities (and, in recordings made
 *   before walker delivery was descoped on 2026-11-15, its FetchingAid ones) that
 *   start in the window, as on the Day page.
 */
import type { DayRecording, PersonState, ResidentDay } from '@/data/contract';
import { DAY_S } from '@/data/day/daySelectors';
import { fallHelpS } from '@/data/home/episodes';
import type { FamilySummary } from './familySummary';

const IN_BED: ReadonlySet<PersonState> = new Set<PersonState>(['LyingInBed', 'SittingInBed']);

/** A window of the day clock that may wrap past midnight. */
export interface NightWindow {
  startS: number;
  endS: number;
}

export function windowLength(w: NightWindow): number {
  return w.startS <= w.endS ? w.endS - w.startS : DAY_S - w.startS + w.endS;
}

/** Seconds into the window of day-clock time `t`, or null outside it. */
export function intoWindow(w: NightWindow, t: number): number | null {
  const d = (((t - w.startS) % DAY_S) + DAY_S) % DAY_S;
  return d < windowLength(w) ? d : null;
}

/** Seconds of [a, b) (day clock, b ≥ a) that fall inside the window. */
function overlap(w: NightWindow, a: number, b: number): number {
  // Split the window into at most two plain intervals of [0, DAY_S).
  const parts: [number, number][] =
    w.startS <= w.endS
      ? [[w.startS, w.endS]]
      : [
          [w.startS, DAY_S],
          [0, w.endS],
        ];
  return parts.reduce((sum, [s, e]) => sum + Math.max(0, Math.min(b, e) - Math.max(a, s)), 0);
}

export function nightWindow(resident: ResidentDay): NightWindow {
  return { startS: resident.sleep.windowStartS, endS: resident.sleep.windowEndS };
}

/** The resident's night as a family summary (see the module comment for each definition). */
export function familyNight(day: DayRecording, resident: ResidentDay): FamilySummary {
  const id = resident.info.id;
  const w = nightWindow(resident);
  const inside = (t: number) => intoWindow(w, t) !== null;
  let inBedS = 0;
  let restingS = 0;
  for (const s of resident.timeline) {
    const d = overlap(w, s.startS, s.endS);
    if (IN_BED.has(s.state)) inBedS += d;
    if (s.state === 'LyingInBed') restingS += d;
  }
  const falls = resident.events.filter(
    (e) => e.residentId === id && e.kind === 'Fall' && inside(e.t),
  ).length;
  const asleepRates = resident.breathing
    .filter((b) => b.residentId === id && inside(b.t))
    .filter((b) => resident.timeline.some((s) => s.asleep && b.t >= s.startS && b.t < s.endS))
    .map((b) => b.rateBpm);
  const endSpan = resident.timeline.find((s) => w.endS > s.startS && w.endS <= s.endS);
  // A day assembled from the home engine counts its own night (which began
  // the evening before the file's day): use those counts. A day that stands
  // for a repeating day (its notes say so) counts over the wrapped window.
  const { sleep } = resident;
  const range = sleep.asleepBreathingRangeBpm;
  return {
    coveredS: windowLength(w),
    coverage: 'night',
    inBedS,
    restingS,
    asleepS: sleep.timeAsleepS,
    bedExits: sleep.bedExits,
    robotHelps:
      sleep.robotHelps ??
      day.robot.filter(
        (a) =>
          a.residentId === id &&
          (a.mode === 'FetchingAid' || a.mode === 'Responding') &&
          inside(a.startS),
      ).length,
    staffVisits:
      sleep.staffVisits ?? day.visits.filter((v) => v.residentId === id && inside(v.startS)).length,
    falls,
    // The day file's own episode records (the room node's, on the day clock), falls in the night.
    fallHelpS: fallHelpS(
      (resident.episodes ?? []).filter((ep) => ep.residentId === id),
      inside,
    ),
    breathing: range
      ? { minBpm: range[0], maxBpm: range[1] }
      : asleepRates.length
        ? { minBpm: Math.min(...asleepRates), maxBpm: Math.max(...asleepRates) }
        : null,
    endedInBed: endSpan ? IN_BED.has(endSpan.state) : false,
  };
}
