/**
 * Windows into the radar pipeline's own signals (`Recording.radarTraces`):
 * the band-passed chest displacement around a time, and the spectrum behind
 * the latest breathing estimate.
 */
import type { BreathingSpectrum, RadarTrace } from '@/data/contract';
import { indexAtOrBefore } from '@/data/timeline/frameIndex';

export interface TracePoint {
  x: number;
  y: number;
}

export interface TraceWindow {
  source: string;
  distanceM: number;
  /** (time s, displacement mm) up to t. */
  points: TracePoint[];
}

/** The last `windowS` seconds of displacement up to t, from whichever radar was estimating. */
export function traceWindow(
  traces: readonly RadarTrace[],
  t: number,
  windowS = 20,
): TraceWindow | null {
  for (const trace of traces) {
    for (const seg of trace.segments) {
      const end = seg.t0 + (seg.displacementMm.length - 1) * trace.dt;
      if (t < seg.t0 || t > end + trace.dt) continue;
      const first = Math.max(0, Math.floor((t - windowS - seg.t0) / trace.dt));
      const last = Math.min(seg.displacementMm.length - 1, Math.floor((t - seg.t0) / trace.dt));
      const points: TracePoint[] = [];
      for (let i = first; i <= last; i++)
        points.push({ x: seg.t0 + i * trace.dt, y: seg.displacementMm[i] ?? 0 });
      return { source: trace.source, distanceM: seg.distanceM, points };
    }
  }
  return null;
}

/** The spectrum of the latest estimate from `source` at or before t, as (bpm, power) points. */
export function spectrumAt(
  traces: readonly RadarTrace[],
  source: string,
  t: number,
): { spectrum: BreathingSpectrum; points: TracePoint[]; peakBpm: number } | null {
  const trace = traces.find((tr) => tr.source === source);
  if (!trace) return null;
  const spectrum = trace.spectra[indexAtOrBefore(trace.spectra, t)];
  if (!spectrum) return null;
  const points = spectrum.psd.map((p, i) => ({
    x: (spectrum.freqHz0 + i * spectrum.dfHz) * 60,
    y: p,
  }));
  const peak = points.reduce((best, p) => (p.y > best.y ? p : best), points[0] ?? { x: 0, y: 0 });
  return { spectrum, points, peakBpm: peak.x };
}
