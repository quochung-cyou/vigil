import { describe, expect, it } from 'vitest';
import type { BreathingSample, WorldFrame } from '@/data/contract';
import {
  currentSample,
  groupBySource,
  outliers,
  stateFromFrames,
  summariseSources,
  updateInterval,
} from './radarSources';

const s = (t: number, source: string, rate: number, truth: number, snr = 20): BreathingSample => ({
  t,
  source,
  residentId: 'r',
  rateBpm: rate,
  truthBpm: truth,
  quality: 10,
  distanceM: 1.6,
  snrDb: snr,
});

const ceiling = [
  s(10, 'ceil', 15.1, 15),
  s(20, 'ceil', 14.9, 15),
  s(30, 'ceil', 15.0, 15),
  s(40, 'ceil', 12.0, 15, -1),
  s(50, 'ceil', 15.2, 15),
];
const robot = [s(180, 'robot', 22.0, 22, 22), s(190, 'robot', 21.9, 22, 22)];

describe('radar sources', () => {
  it('never pools radars', () => {
    const g = groupBySource([...ceiling, ...robot]);
    expect([...g.keys()]).toEqual(['ceil', 'robot']);
    expect(g.get('robot')?.length).toBe(2);
  });

  it('takes each radar update interval from its own estimates', () => {
    expect(updateInterval(ceiling)).toBe(10);
    expect(updateInterval([ceiling[0] as BreathingSample])).toBeNull();
  });

  it('finds the outlier and says what the resident was doing', () => {
    const o = outliers(ceiling, (t) => (t === 40 ? 'SittingInBed' : 'LyingInBed'));
    expect(o).toHaveLength(1);
    expect(o[0]?.t).toBe(40);
    expect(o[0]?.state).toBe('SittingInBed');
    expect(o[0]?.errorBpm).toBeCloseTo(-3);
  });

  it('summarises per source', () => {
    const sum = summariseSources([...ceiling, ...robot], () => null);
    expect(sum.map((x) => x.source)).toEqual(['ceil', 'robot']);
    expect(sum[1]?.stats.count).toBe(2);
  });

  it('ages a reading out after 1.5 update intervals', () => {
    expect(currentSample(ceiling, 'ceil', 55, 10)?.t).toBe(50);
    expect(currentSample(ceiling, 'ceil', 66, 10)).toBeNull();
    expect(currentSample(ceiling, 'robot', 55, 10)).toBeNull();
  });

  it('reads the state from the frame at or before t', () => {
    const frames = [
      { t: 0, people: [{ id: 'r', truthState: 'LyingInBed' }] },
      { t: 1, people: [{ id: 'r', truthState: 'SittingInBed' }] },
    ] as unknown as WorldFrame[];
    const at = stateFromFrames(frames, 'r');
    expect(at(0.5)).toBe('LyingInBed');
    expect(at(3)).toBe('SittingInBed');
    expect(at(-1)).toBeNull();
  });
});
