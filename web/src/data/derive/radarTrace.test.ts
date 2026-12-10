import { describe, expect, it } from 'vitest';
import type { RadarTrace } from '@/data/contract';
import { spectrumAt, traceWindow } from './radarTrace';

const traces: RadarTrace[] = [
  {
    source: 'ceiling-node-1',
    dt: 0.1,
    segments: [
      {
        t0: 10,
        distanceM: 1.6,
        displacementMm: Array.from({ length: 301 }, (_, i) => Math.sin(i / 10)),
      },
    ],
    spectra: [
      { t: 20, freqHz0: 0.1, dfHz: 0.05, psd: [1, 5, 2] },
      { t: 30, freqHz0: 0.1, dfHz: 0.05, psd: [1, 2, 9] },
    ],
  },
];

describe('traceWindow', () => {
  it('returns the last window of samples up to t', () => {
    const w = traceWindow(traces, 25, 5);
    expect(w?.source).toBe('ceiling-node-1');
    expect(w?.distanceM).toBe(1.6);
    expect(w?.points[0]?.x).toBeCloseTo(20);
    expect(w?.points[w.points.length - 1]?.x).toBeCloseTo(25);
    expect(w?.points).toHaveLength(51);
  });

  it('is null outside every segment', () => {
    expect(traceWindow(traces, 5)).toBeNull();
    expect(traceWindow(traces, 100)).toBeNull();
  });
});

describe('spectrumAt', () => {
  it('uses the latest estimate and converts to breaths per minute', () => {
    const s = spectrumAt(traces, 'ceiling-node-1', 25);
    expect(s?.spectrum.t).toBe(20);
    expect(s?.points.map((p) => p.x)).toEqual(
      [6, 9, 12].map((v) => expect.closeTo(v, 6) as number),
    );
    expect(s?.peakBpm).toBeCloseTo(9);
    expect(spectrumAt(traces, 'ceiling-node-1', 31)?.peakBpm).toBeCloseTo(12);
    expect(spectrumAt(traces, 'robot', 25)).toBeNull();
  });
});
