/**
 * Breathing samples as chart series and readouts. Estimates are sparse
 * (one every ~10 s while a sensor has the chest in view), so lines break
 * across gaps instead of drawing through times with no measurement.
 */
import type { BreathingSample } from '@/data/contract';
import type { BandPoint, ChartPoint } from '@/charts/linePath';
import { countAtOrBefore } from '@/data/timeline/frameIndex';
import { formatNumber, formatSigned } from '@/lib/format';
import { sourceLabel } from '@/dashboard/alarms/severity';

/** Break a line where two samples are further apart than this (seconds). */
export const BREATHING_MAX_GAP_S = 25;

export interface BreathingSeries {
  estimate: ChartPoint[];
  truth: ChartPoint[];
  /** The estimate's error at every sample: the span between it and the truth. */
  error: BandPoint[];
}

export function breathingSeries(samples: readonly BreathingSample[]): BreathingSeries {
  return {
    estimate: samples.map((s) => ({ x: s.t, y: s.rateBpm })),
    truth: samples.map((s) => ({ x: s.t, y: s.truthBpm })),
    error: samples.map((s) => ({
      x: s.t,
      lo: Math.min(s.rateBpm, s.truthBpm),
      hi: Math.max(s.rateBpm, s.truthBpm),
    })),
  };
}

/** Samples at or before playback time t (ascending input). */
export function samplesUntil(samples: readonly BreathingSample[], t: number): BreathingSample[] {
  return samples.slice(0, countAtOrBefore(samples, t));
}

/** The sample at exactly time x, if any (for tooltip footers). */
export function sampleAt(samples: readonly BreathingSample[], x: number): BreathingSample | null {
  return samples.find((s) => Math.abs(s.t - x) < 1e-6) ?? null;
}

/** "Ceiling node · SNR 22.9 dB · 1.62 m · quality 11.9" */
export function sampleDetail(sample: BreathingSample): string {
  return [
    sourceLabel(sample.source),
    `SNR ${formatNumber(sample.snrDb, 1)} dB`,
    `${formatNumber(sample.distanceM, 2)} m`,
    `quality ${formatNumber(sample.quality, 1)}`,
  ].join(' · ');
}

export interface EstimateDelta {
  errorBpm: number;
  text: string;
  direction: 'up' | 'down' | 'flat';
}

/** Estimate minus truth, rounded for display; |error| < 0.05 reads as flat. */
export function estimateDelta(sample: BreathingSample): EstimateDelta {
  const errorBpm = sample.rateBpm - sample.truthBpm;
  const direction = Math.abs(errorBpm) < 0.05 ? 'flat' : errorBpm > 0 ? 'up' : 'down';
  return { errorBpm, text: `${formatSigned(errorBpm, 1)} vs truth`, direction };
}
