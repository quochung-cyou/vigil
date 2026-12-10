/**
 * A short, kind summary for family members, computed only from what was
 * recorded. Works for any period: a night episode today, a full day when
 * the day recording arrives (pass its segments, events and range).
 */
import type { AlarmEpisode, BreathingSample, CareEvent, PersonState } from '@/data/contract';
import type { StateSegment } from '@/data/derive/stateSegments';
import { fallHelpS } from '@/data/home/episodes';
import type { TimeRange } from '@/data/timeline/clock';

export interface FamilyInput {
  residentId: string;
  segments: readonly StateSegment[];
  events: readonly CareEvent[];
  /** The room node's recorded alarm episodes (data/home/episodes). */
  episodes: readonly AlarmEpisode[];
  breathing: readonly BreathingSample[];
  range: TimeRange;
}

export interface FamilySummary {
  /** Seconds the summary covers. */
  coveredS: number;
  /** A day (≥ 20 h), a resident's night (from the day file) or a shorter episode, so the wording can match. */
  coverage: 'day' | 'night' | 'episode';
  /** Lying or sitting up in bed. */
  inBedS: number;
  /** Lying in bed (the closest proxy for sleep a 10 Hz episode offers). */
  restingS: number;
  /** Time asleep, when the source has a sleep summary (the day file); null otherwise. */
  asleepS: number | null;
  bedExits: number;
  /** Times the robot came to the resident (recordings made before walker delivery was descoped
   *  on 2026-11-15 also count its walker errands, data/walkerDescope.ts). */
  robotHelps: number;
  staffVisits: number;
  falls: number;
  /**
   * Seconds from the first fall the room node raised to a carer arriving at
   * that episode (null without a fall or arrival).
   */
  fallHelpS: number | null;
  breathing: { minBpm: number; maxBpm: number } | null;
  /** The last known state is in bed. */
  endedInBed: boolean;
}

const IN_BED: ReadonlySet<PersonState> = new Set<PersonState>(['LyingInBed', 'SittingInBed']);

function count(events: readonly CareEvent[], kinds: readonly CareEvent['kind'][]): number {
  return events.filter((e) => kinds.includes(e.kind)).length;
}

export function familySummary(input: FamilyInput): FamilySummary {
  const events = input.events.filter((e) => e.residentId === input.residentId);
  const samples = input.breathing.filter((s) => s.residentId === input.residentId);
  const coveredS = Math.max(0, input.range.end - input.range.start);
  let inBedS = 0;
  let restingS = 0;
  for (const s of input.segments) {
    const d = s.end - s.start;
    if (IN_BED.has(s.state)) inBedS += d;
    if (s.state === 'LyingInBed') restingS += d;
  }
  const episodes = input.episodes.filter((ep) => ep.residentId === input.residentId);
  const rates = samples.map((s) => s.rateBpm);
  const last = input.segments[input.segments.length - 1];
  return {
    coveredS,
    coverage: coveredS >= 20 * 3600 ? 'day' : 'episode',
    inBedS,
    restingS,
    asleepS: null,
    bedExits: count(events, ['BedExit']),
    robotHelps: count(events, ['RobotBroughtAid', 'RobotArrived']),
    staffVisits: count(events, ['StaffArrived']),
    falls: count(events, ['Fall']),
    fallHelpS: fallHelpS(episodes),
    breathing: rates.length ? { minBpm: Math.min(...rates), maxBpm: Math.max(...rates) } : null,
    endedInBed: last ? IN_BED.has(last.state) : false,
  };
}
