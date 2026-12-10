/**
 * Breathing estimates per radar (the ceiling unit and the robot's head
 * radar measure different things at different distances, so they are never
 * pooled; ledger D-15, D-16), each radar's own update interval, and the
 * estimates whose error stands out, with what the resident was doing then.
 */
import type { BreathingSample, PersonState, WorldFrame } from '@/data/contract';
import { breathingError, breathingStats, type BreathingStats } from '@/data/derive/breathingStats';
import { quantile } from '@/lib/math';

const median = (v: readonly number[]) => quantile(v, 0.5);

export interface Outlier {
  readonly t: number;
  readonly rateBpm: number;
  readonly truthBpm: number;
  readonly errorBpm: number;
  readonly snrDb: number;
  /** The resident's (simulator) state at the estimate, if the recording has the frame. */
  readonly state: PersonState | null;
}

export interface SourceSummary {
  readonly source: string;
  readonly stats: BreathingStats;
  /** Median time between this radar's consecutive estimates, s (null with < 2). */
  readonly intervalS: number | null;
  readonly outliers: readonly Outlier[];
}

/** An error is an outlier above max(1 /min, 4 x the median absolute deviation) [D]. */
export const OUTLIER_FLOOR_BPM = 1;
export const OUTLIER_MADS = 4;

export function groupBySource(samples: readonly BreathingSample[]): Map<string, BreathingSample[]> {
  const out = new Map<string, BreathingSample[]>();
  for (const s of samples) {
    const list = out.get(s.source);
    if (list) list.push(s);
    else out.set(s.source, [s]);
  }
  return out;
}

export function updateInterval(samples: readonly BreathingSample[]): number | null {
  if (samples.length < 2) return null;
  const ts = samples.map((s) => s.t).sort((a, b) => a - b);
  const gaps = ts.slice(1).map((t, i) => t - (ts[i] as number));
  return median(gaps);
}

export function outliers(
  samples: readonly BreathingSample[],
  stateAt: (t: number) => PersonState | null,
): Outlier[] {
  if (samples.length < 3) return [];
  const errors = samples.map(breathingError);
  const m = median(errors);
  const mad = median(errors.map((e) => Math.abs(e - m)));
  const limit = Math.max(OUTLIER_FLOOR_BPM, OUTLIER_MADS * mad);
  return samples
    .filter((s) => Math.abs(breathingError(s) - m) > limit)
    .map((s) => ({
      t: s.t,
      rateBpm: s.rateBpm,
      truthBpm: s.truthBpm,
      errorBpm: breathingError(s),
      snrDb: s.snrDb,
      state: stateAt(s.t),
    }));
}

export function summariseSources(
  samples: readonly BreathingSample[],
  stateAt: (t: number) => PersonState | null,
): SourceSummary[] {
  const out: SourceSummary[] = [];
  for (const [source, list] of groupBySource(samples)) {
    const stats = breathingStats(list);
    if (!stats) continue;
    out.push({ source, stats, intervalS: updateInterval(list), outliers: outliers(list, stateAt) });
  }
  return out;
}

/** The newest sample of `source` at or before t, if it is still current (within 1.5 intervals). */
export function currentSample(
  samples: readonly BreathingSample[],
  source: string,
  t: number,
  intervalS: number | null,
): BreathingSample | null {
  let best: BreathingSample | null = null;
  for (const s of samples) {
    if (s.source !== source || s.t > t) continue;
    if (!best || s.t > best.t) best = s;
  }
  if (!best || intervalS === null) return best;
  return t - best.t <= 1.5 * intervalS ? best : null;
}

/** The resident's simulator state at t from the recording's frames (nearest frame at or before t). */
export function stateFromFrames(
  frames: readonly WorldFrame[],
  residentId: string,
): (t: number) => PersonState | null {
  return (t: number) => {
    let lo = 0;
    let hi = frames.length - 1;
    if (hi < 0) return null;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if ((frames[mid] as WorldFrame).t <= t) lo = mid;
      else hi = mid - 1;
    }
    const f = frames[lo] as WorldFrame;
    if (f.t > t) return null;
    return f.people.find((p) => p.id === residentId)?.truthState ?? null;
  };
}
