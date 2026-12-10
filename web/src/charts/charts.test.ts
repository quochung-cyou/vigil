import { describe, expect, it } from 'vitest';
import { areaPath, bandPath, linePath, nearestIndex, splitRuns } from './linePath';
import { extent, fittingTicks, linearScale, niceDomain, niceStep, niceTicks } from './scale';
import { clockStep, clockTicks } from './timeTicks';

describe('linearScale', () => {
  it('maps and inverts', () => {
    const s = linearScale([0, 10], [100, 200]);
    expect(s(5)).toBe(150);
    expect(s.invert(175)).toBe(7.5);
  });

  it('handles an empty domain', () => {
    const s = linearScale([3, 3], [0, 100]);
    expect(s(3)).toBe(0);
    expect(s.invert(50)).toBe(3);
  });
});

describe('nice ticks', () => {
  it('chooses 1-2-2.5-5 steps', () => {
    expect(niceStep(10, 5)).toBe(2);
    expect(niceStep(1, 4)).toBe(0.25);
    expect(niceStep(37, 5)).toBe(10);
  });

  it('places ticks inside the range on step multiples', () => {
    expect(niceTicks(0, 10, 5)).toEqual([0, 2, 4, 6, 8, 10]);
    expect(niceTicks(12.3, 22.1, 5)).toEqual([14, 16, 18, 20, 22]);
    expect(niceTicks(5, 5)).toEqual([5]);
  });

  it('keeps as many ticks as leave each label its room, never a finer step', () => {
    const room = () => 24;
    expect(fittingTicks(0, 1, 5, 226, room)).toEqual([0, 0.2, 0.4, 0.6, 0.8, 1]);
    // 86 px: 0.2 apart is 17 px; 0.25 (four intervals) is passed over; 0.5 is 43 px.
    expect(fittingTicks(0, 1, 5, 86, room)).toEqual([0, 0.5, 1]);
    expect(fittingTicks(0, 1, 5, 30, room)).toEqual([0, 1]);
    expect(fittingTicks(0, 80, 4, 300, room)).toEqual([0, 20, 40, 60, 80]);
    expect(fittingTicks(5, 5, 5, 100, room)).toEqual([5]);
    // The system page's event lanes (#264): an 18-minute night on a 234 px axis and on a 120 px
    // one, each label ("1000 s") and its gap 34 px.
    const night = () => 34;
    expect(fittingTicks(0, 1080, 6, 234, night)).toEqual([0, 200, 400, 600, 800, 1000]);
    expect(fittingTicks(0, 1080, 6, 120, night)).toEqual([0, 500, 1000]);
  });

  it('widens a domain to nice bounds', () => {
    expect(niceDomain(12.3, 22.1, 5)).toEqual([12, 24]);
    expect(niceDomain(4, 4)).toEqual([3, 5]);
  });

  it('finds the extent of finite values', () => {
    expect(extent([3, Number.NaN, -1, 8])).toEqual([-1, 8]);
    expect(extent([])).toBeNull();
  });
});

describe('clock ticks', () => {
  it('labels round wall-clock times', () => {
    // t = 0 is 02:10:00; seven minutes of recording.
    const ticks = clockTicks([0, 420], 7800, 7);
    expect(clockStep(420, 7)).toBe(60);
    expect(ticks.map((t) => t.label)).toEqual([
      '02:10',
      '02:11',
      '02:12',
      '02:13',
      '02:14',
      '02:15',
      '02:16',
      '02:17',
    ]);
    expect(ticks[1]?.value).toBe(60);
  });

  it('aligns to the clock, not to t = 0', () => {
    const ticks = clockTicks([0, 100], 7815, 4);
    expect(ticks[0]).toEqual({ value: 15, label: '02:10:30' });
  });
});

describe('line paths', () => {
  const pts = [
    { x: 0, y: 1 },
    { x: 1, y: 2 },
    { x: 5, y: 3 },
    { x: 6, y: Number.NaN },
    { x: 7, y: 4 },
  ];
  const id = (v: number) => v;

  it('splits runs at gaps and non-finite values', () => {
    expect(splitRuns(pts, 2).map((r) => r.length)).toEqual([2, 1, 1]);
  });

  it('draws one sub-path per run', () => {
    expect(linePath(pts, id, id, 2)).toBe('M0,1L1,2M5,3M7,4');
    expect(areaPath(pts.slice(0, 2), id, id, 0)).toBe('M0,0L0,1L1,2L1,0Z');
  });

  it('draws a band out along its upper values and back along its lower ones, per run', () => {
    const band = [
      { x: 0, lo: 1, hi: 2 },
      { x: 1, lo: 1.5, hi: 3 },
      { x: 5, lo: 2, hi: 2.5 },
      { x: 6, lo: Number.NaN, hi: 4 },
      // Same x twice (two sensors at one time): each keeps its own lower value.
      { x: 7, lo: 3, hi: 4 },
      { x: 7, lo: 3.5, hi: 5 },
    ];
    expect(bandPath(band, id, id, 2)).toBe('M0,2L1,3L1,1.5L0,1ZM5,2.5L5,2ZM7,4L7,5L7,3.5L7,3Z');
  });

  it('finds the nearest point by x', () => {
    expect(nearestIndex(pts, 0.4)).toBe(0);
    expect(nearestIndex(pts, 0.6)).toBe(1);
    expect(nearestIndex(pts, 100)).toBe(4);
    expect(nearestIndex([], 1)).toBe(-1);
  });
});
