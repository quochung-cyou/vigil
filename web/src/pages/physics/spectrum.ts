/**
 * The power spectrum behind a breathing estimate, as chart points in breaths
 * per minute, plus the lookups the spectrum panel needs.
 */
import type { BreathingSample, BreathingSpectrum, RadarTrace } from '@/data/contract';
import type { ChartPoint } from '@/charts/linePath';

export interface SpectrumAt {
  source: string;
  spectrum: BreathingSpectrum;
  /** The estimate read from this spectrum, when the sample is in the recording. */
  sample: BreathingSample | null;
}

/**
 * PSD bins as points: x in breaths per minute, y relative to the spectrum's
 * own peak (1 at the peak). The recording's values are an unnormalised
 * periodogram summed over the analysed range points, whose absolute scale
 * has no physical meaning on its own (ledger D-20); the rate only depends on
 * where the peak is, and the product's quality on the peak's share.
 */
export function spectrumPoints(spectrum: BreathingSpectrum): ChartPoint[] {
  const peak = Math.max(...spectrum.psd, 0);
  return spectrum.psd.map((y, i) => ({
    x: (spectrum.freqHz0 + i * spectrum.dfHz) * 60,
    y: peak > 0 ? y / peak : 0,
  }));
}

/**
 * The newest spectrum at or before t across all radars; before the first
 * estimate, the first spectrum of the recording (the panel labels its time).
 */
export function spectrumAt(
  traces: readonly RadarTrace[],
  samples: readonly BreathingSample[],
  t: number,
): SpectrumAt | null {
  let best: { source: string; spectrum: BreathingSpectrum } | null = null;
  let first: { source: string; spectrum: BreathingSpectrum } | null = null;
  for (const trace of traces) {
    for (const spectrum of trace.spectra) {
      if (!first || spectrum.t < first.spectrum.t) first = { source: trace.source, spectrum };
      if (spectrum.t <= t && (!best || spectrum.t > best.spectrum.t)) {
        best = { source: trace.source, spectrum };
      }
    }
  }
  const chosen = best ?? first;
  if (!chosen) return null;
  const sample =
    samples.find((s) => s.source === chosen.source && Math.abs(s.t - chosen.spectrum.t) < 0.05) ??
    null;
  return { ...chosen, sample };
}

/** Every reason the radar's gate refuses an estimate, in its order (SpectrumEstimate `flag`). */
export const REFUSED_FLAGS = ['motion', 'lowSignal', 'pause', 'irregular'] as const;
export type RefusedFlag = (typeof REFUSED_FLAGS)[number];

/** Each refusal in words: a Record over RefusedFlag, so a flag without words does not compile. */
const REFUSED: Record<RefusedFlag, string> = {
  motion: 'refused: body motion in the window',
  lowSignal: 'refused: breathing signal too weak',
  pause: 'refused: breathing collapsed inside the window (a pause)',
  irregular: 'refused: no dominant breathing peak',
};

function isRefusedFlag(flag: string): flag is RefusedFlag {
  return (REFUSED_FLAGS as readonly string[]).includes(flag);
}

/**
 * What the product measured about this estimate from the IQ, and whether it
 * reported it (ledger D-18). Recordings made before the pipeline measured
 * its own SNR carry no `estimate`, and then there is nothing to say.
 */
export function estimateNote(spectrum: BreathingSpectrum): string | null {
  const e = spectrum.estimate;
  if (!e) return null;
  const status =
    e.flag === 'ok' ? 'reported' : isRefusedFlag(e.flag) ? REFUSED[e.flag] : `refused (${e.flag})`;
  return `${status} · SNR from the IQ: echo ${e.echoSnrDb.toFixed(1)} dB, breathing ${e.motionSnrDb.toFixed(1)} dB`;
}

/** Axis labels for large power values: 0, 50K, 100K … (one style per axis). */
export function formatPower(value: number): string {
  const abs = Math.abs(value);
  if (abs >= 1e6) return `${Math.round(value / 1e5) / 10}M`;
  if (abs >= 1e4) return `${Math.round(value / 1e3)}K`;
  if (abs >= 1e3) return `${Math.round(value / 100) / 10}K`;
  return String(Math.round(value * 10) / 10);
}
