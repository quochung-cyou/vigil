/**
 * Values derived from the perception files for display: counts and shares
 * only, computed the same way every time, never a score the scorer did not
 * produce. Pure functions, unit-tested.
 */
import type { ClassScore, PerceptionFrame, RealDatasetResult } from '@/data/contract';
import type { ValidationConfiguration, ValidationRound } from './scores';

export interface HistogramBin {
  x0: number;
  x1: number;
  count: number;
}

/** Counts in bins of `width` aligned to multiples of `width`, covering every value. */
export function histogram(values: readonly number[], width: number): HistogramBin[] {
  if (values.length === 0 || !(width > 0)) return [];
  let min = Infinity;
  let max = -Infinity;
  for (const v of values) {
    if (v < min) min = v;
    if (v > max) max = v;
  }
  const first = Math.floor(min / width);
  const n = Math.floor(max / width) - first + 1;
  const bins: HistogramBin[] = Array.from({ length: n }, (_, i) => ({
    x0: (first + i) * width,
    x1: (first + i + 1) * width,
    count: 0,
  }));
  for (const v of values) (bins[Math.floor(v / width) - first] as HistogramBin).count += 1;
  return bins;
}

/** Nearest-rank percentile (q in [0, 1]) of unsorted values. */
export function percentile(values: readonly number[], q: number): number {
  if (values.length === 0) return Number.NaN;
  const sorted = [...values].sort((a, b) => a - b);
  const rank = Math.min(sorted.length, Math.max(1, Math.ceil(q * sorted.length)));
  return sorted[rank - 1] as number;
}

/** Most people found in any one frame (sizes the 3D marker pool). */
export function maxPeoplePerFrame(frames: readonly PerceptionFrame[]): number {
  let max = 0;
  for (const f of frames) if (f.people.length > max) max = f.people.length;
  return max;
}

/** A named metric of a result; a missing name is an error (the page never shows a guess). */
export function metric(scores: readonly ClassScore[], name: string): number {
  const found = scores.find((s) => s.class === name);
  if (!found) throw new Error(`no metric "${name}"`);
  return found.value;
}

/** The UR Fall result for a variant ("… (int8)"). */
export function realResultFor(
  results: readonly RealDatasetResult[],
  variant: string,
): RealDatasetResult | null {
  return results.find((r) => r.name.endsWith(`(${variant})`)) ?? null;
}

export interface RoundSummary {
  round: number;
  candidate: ValidationConfiguration;
  best: number;
  /** Configurations at the lowest cost other than the candidate. */
  lowest: ValidationConfiguration[];
  /** True when some single change lowers the candidate's cost. */
  improved: boolean;
}

export function summarizeRound(round: ValidationRound): RoundSummary {
  const candidate = round.configurations.find((c) => c.configuration.startsWith('candidate'));
  if (!candidate) throw new Error(`round ${round.round} has no candidate`);
  const best = Math.min(...round.configurations.map((c) => c.cost));
  return {
    round: round.round,
    candidate,
    best,
    lowest: round.configurations.filter((c) => c.cost === best && c !== candidate),
    improved: best < candidate.cost,
  };
}
