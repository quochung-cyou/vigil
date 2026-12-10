import { describe, expect, it } from 'vitest';
import type { BreathingSample, RadarTrace } from '@/data/contract';
import { REFUSED_FLAGS, estimateNote, formatPower, spectrumAt, spectrumPoints } from './spectrum';

const spec = (t: number) => ({ t, freqHz0: 0.1, dfHz: 0.05, psd: [1, 4, 2] });

const traces: RadarTrace[] = [
  { source: 'ceiling-node-1', dt: 0.1, segments: [], spectra: [spec(30), spec(40)] },
  { source: 'robot', dt: 0.1, segments: [], spectra: [spec(170)] },
];

const samples = [
  { t: 40.01, source: 'ceiling-node-1', rateBpm: 13.5, truthBpm: 13.5 },
  { t: 170, source: 'robot', rateBpm: 22, truthBpm: 22 },
] as unknown as BreathingSample[];

describe('spectrum helpers', () => {
  it('converts bins to breaths per minute, relative to the peak', () => {
    expect(spectrumPoints(spec(0)).map((p) => Math.round(p.x * 10) / 10)).toEqual([6, 9, 12]);
    expect(spectrumPoints(spec(0)).map((p) => p.y)).toEqual([0.25, 1, 0.5]);
    expect(spectrumPoints({ ...spec(0), psd: [0, 0] }).map((p) => p.y)).toEqual([0, 0]);
  });

  it('takes the newest spectrum at or before t, with its estimate', () => {
    const at = spectrumAt(traces, samples, 100);
    expect(at?.spectrum.t).toBe(40);
    expect(at?.source).toBe('ceiling-node-1');
    expect(at?.sample?.rateBpm).toBe(13.5);
    expect(spectrumAt(traces, samples, 200)?.source).toBe('robot');
  });

  it('falls back to the first spectrum before any estimate, and to null without traces', () => {
    expect(spectrumAt(traces, samples, 0)?.spectrum.t).toBe(30);
    expect(spectrumAt(traces, samples, 0)?.sample).toBeNull();
    expect(spectrumAt([], samples, 50)).toBeNull();
  });

  it('states what the product measured and whether it reported the estimate', () => {
    expect(estimateNote(spec(0))).toBeNull();
    const ok = { rateBpm: 14, quality: 9, echoSnrDb: 23.14, motionSnrDb: 18.4, flag: 'ok' };
    expect(estimateNote({ ...spec(0), estimate: ok })).toBe(
      'reported · SNR from the IQ: echo 23.1 dB, breathing 18.4 dB',
    );
    expect(estimateNote({ ...spec(0), estimate: { ...ok, flag: 'lowSignal' } })).toMatch(
      /^refused: breathing signal too weak/,
    );
  });

  it('says in words why each refused estimate was refused, the breath pause included', () => {
    const ok = { rateBpm: 14, quality: 9, echoSnrDb: 23.14, motionSnrDb: 18.4, flag: 'ok' };
    expect([...REFUSED_FLAGS]).toEqual(['motion', 'lowSignal', 'pause', 'irregular']);
    const notes = REFUSED_FLAGS.map((flag) =>
      estimateNote({ ...spec(0), estimate: { ...ok, flag } }),
    );
    expect(
      notes.every((n) => n !== null && /^refused: /.test(n) && !n.startsWith('refused (')),
    ).toBe(true);
    expect(new Set(notes).size).toBe(REFUSED_FLAGS.length);
    expect(estimateNote({ ...spec(0), estimate: { ...ok, flag: 'pause' } })).toBe(
      'refused: breathing collapsed inside the window (a pause) · SNR from the IQ: echo 23.1 dB, breathing 18.4 dB',
    );
    expect(estimateNote({ ...spec(0), estimate: { ...ok, flag: 'other' } })).toMatch(
      /^refused \(other\)/,
    );
  });

  it('formats large power values compactly', () => {
    expect(formatPower(0)).toBe('0');
    expect(formatPower(2500)).toBe('2.5K');
    expect(formatPower(175000)).toBe('175K');
    expect(formatPower(3_400_000)).toBe('3.4M');
  });
});
