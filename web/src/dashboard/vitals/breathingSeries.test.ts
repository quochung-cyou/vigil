import { describe, expect, it } from 'vitest';
import type { BreathingSample } from '@/data/contract';
import {
  breathingSeries,
  estimateDelta,
  sampleAt,
  sampleDetail,
  samplesUntil,
} from './breathingSeries';

function sample(
  t: number,
  rate: number,
  truth: number,
  source = 'ceiling-node-1',
): BreathingSample {
  return {
    t,
    residentId: 'r1',
    source,
    rateBpm: rate,
    truthBpm: truth,
    quality: 11.94,
    distanceM: 1.62,
    snrDb: 22.91,
  };
}

const samples = [sample(30, 13.5, 13.5), sample(40, 13.6, 13.5), sample(171.5, 22.06, 22, 'robot')];

describe('breathing series', () => {
  it('maps estimate and truth to points', () => {
    const s = breathingSeries(samples);
    expect(s.estimate.map((p) => p.y)).toEqual([13.5, 13.6, 22.06]);
    expect(s.truth[2]).toEqual({ x: 171.5, y: 22 });
  });

  it('spans the error from the estimate to the truth, either side', () => {
    const s = breathingSeries([...samples, sample(200, 13.36, 14.12)]);
    expect(s.error[1]).toEqual({ x: 40, lo: 13.5, hi: 13.6 });
    expect(s.error[3]).toEqual({ x: 200, lo: 13.36, hi: 14.12 });
    // No error, no area.
    expect(s.error[0]).toEqual({ x: 30, lo: 13.5, hi: 13.5 });
  });

  it('keeps the samples up to the playback time', () => {
    expect(samplesUntil(samples, 39.9)).toHaveLength(1);
    expect(samplesUntil(samples, 500)).toHaveLength(3);
  });

  it('finds a sample by time and describes it', () => {
    expect(sampleAt(samples, 171.5)?.source).toBe('robot');
    expect(sampleAt(samples, 100)).toBeNull();
    expect(sampleDetail(samples[0]!)).toBe('Ceiling node · SNR 22.9 dB · 1.62 m · quality 11.9');
  });

  it('reports the estimate error against truth', () => {
    expect(estimateDelta(samples[1]!)).toMatchObject({ text: '+0.1 vs truth', direction: 'up' });
    expect(estimateDelta(samples[0]!).direction).toBe('flat');
    expect(estimateDelta(sample(0, 13.36, 14.12)).text).toBe('−0.8 vs truth');
  });
});
