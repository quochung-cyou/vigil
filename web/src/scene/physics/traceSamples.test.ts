import { describe, expect, it } from 'vitest';
import type { RadarTrace, WorldFrame } from '@/data/contract';
import { fillTraceBuffer, radarActiveAt, traceFromFrames, traceFromRadar } from './traceSamples';

const frames = [0, 1, 2, 3, 4].map(
  (t) => ({ t, people: [{ id: 'r1', breathM: t * 0.001 }] }) as unknown as WorldFrame,
);

const trace: RadarTrace = {
  source: 'ceiling-node-1',
  dt: 0.5,
  segments: [
    { t0: 10, distanceM: 1.6, displacementMm: [0, 1, 2, 3, 4, 5] },
    { t0: 20, distanceM: 1.6, displacementMm: [2, 2] },
  ],
  spectra: [],
};

describe('breathing trace', () => {
  it('takes the window of frames ending at t', () => {
    const pts = traceFromFrames(frames, 'r1', 4, 2);
    expect(pts.map((p) => p.u)).toEqual([0, 0.5, 1]);
    expect(pts[2]?.displacementM).toBeCloseTo(0.004);
  });

  it('reads the radar segment samples in millimetres', () => {
    const pts = traceFromRadar(trace, 12, 1);
    expect(pts.map((p) => p.u)).toEqual([0, 0.5, 1]);
    expect(pts[0]?.displacementM).toBeCloseTo(0.002);
    expect(pts[2]?.displacementM).toBeCloseTo(0.004);
  });

  it('drops to zero across a gap between segments', () => {
    const pts = traceFromRadar(trace, 21, 10);
    const zeros = pts.filter((p) => p.displacementM === 0);
    expect(zeros.length).toBeGreaterThanOrEqual(2);
    expect(radarActiveAt(trace, 15)).toBe(false);
    expect(radarActiveAt(trace, 11)).toBe(true);
  });

  it('resamples into a fixed buffer, interpolating between points', () => {
    const out = new Float32Array(3 * 3);
    fillTraceBuffer(
      [
        { u: 0, displacementM: 0 },
        { u: 1, displacementM: 1 },
      ],
      out,
      (u, d) => [u, d, 0],
    );
    expect([...out]).toEqual([0, 0, 0, 0.5, 0.5, 0, 1, 1, 0]);
  });

  it('holds zero for an empty trace', () => {
    const out = new Float32Array(6);
    fillTraceBuffer([], out, (u, d) => [u, d, 7]);
    expect([...out]).toEqual([0, 0, 7, 1, 0, 7]);
  });
});
