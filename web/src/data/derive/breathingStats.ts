/** Accuracy of the radar breathing estimate against the simulator's truth. */
import type { BreathingSample } from '@/data/contract';
import { mean, quantile } from '@/lib/math';

export interface BreathingStats {
  readonly count: number;
  /** Mean of (estimate − truth), breaths/min. */
  readonly biasBpm: number;
  readonly meanAbsErrorBpm: number;
  readonly rmseBpm: number;
  /** 95th percentile of the absolute error. */
  readonly p95AbsErrorBpm: number;
  readonly meanSnrDb: number;
  readonly meanQuality: number;
  readonly minDistanceM: number;
  readonly maxDistanceM: number;
}

export function breathingError(sample: BreathingSample): number {
  return sample.rateBpm - sample.truthBpm;
}

export function breathingStats(samples: readonly BreathingSample[]): BreathingStats | null {
  if (samples.length === 0) return null;
  const errors = samples.map(breathingError);
  const abs = errors.map(Math.abs);
  return {
    count: samples.length,
    biasBpm: mean(errors),
    meanAbsErrorBpm: mean(abs),
    rmseBpm: Math.sqrt(mean(errors.map((e) => e * e))),
    p95AbsErrorBpm: quantile(abs, 0.95),
    meanSnrDb: mean(samples.map((s) => s.snrDb)),
    meanQuality: mean(samples.map((s) => s.quality)),
    minDistanceM: Math.min(...samples.map((s) => s.distanceM)),
    maxDistanceM: Math.max(...samples.map((s) => s.distanceM)),
  };
}

export function samplesFor(
  samples: readonly BreathingSample[],
  residentId: string,
): BreathingSample[] {
  return samples.filter((s) => s.residentId === residentId);
}
