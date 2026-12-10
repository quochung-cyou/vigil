import { describe, expect, it } from 'vitest';
import { mixHex, withAlpha } from './color';
import {
  formatAgo,
  formatClock,
  formatDuration,
  formatNumber,
  formatSigned,
  formatTimer,
  splitFactSource,
} from './format';
import {
  boundsOf,
  centroid,
  distanceToSegment,
  offsetPolygon,
  pointInPolygon,
  signedArea,
} from './geometry2d';
import { clamp, damp, lerpAngle, quantile, wrapAngle } from './math';
import { hashString, seededRandom } from './random';

describe('format', () => {
  it('formats wall clocks and wraps past midnight', () => {
    expect(formatClock(7800)).toBe('02:10:00');
    expect(formatClock(7800, false)).toBe('02:10');
    expect(formatClock(86400 + 61)).toBe('00:01:01');
  });

  it('formats durations and timers', () => {
    expect(formatDuration(8.9)).toBe('8 s');
    expect(formatDuration(125)).toBe('2 min 05 s');
    expect(formatDuration(3840)).toBe('1 h 04 min');
    expect(formatTimer(65)).toBe('1:05');
    expect(formatTimer(3725)).toBe('1:02:05');
  });

  it('formats numbers with a true minus sign', () => {
    expect(formatNumber(1234.56, 1)).toBe('1,234.6');
    expect(formatSigned(0.42)).toBe('+0.4');
    expect(formatSigned(-1.25, 2)).toBe('−1.25');
    expect(formatSigned(0.01)).toBe('0.0');
    expect(formatNumber(Number.NaN)).toBe('–');
  });

  it('says how long ago and splits fact sources', () => {
    expect(formatAgo(10, 12)).toBe('just now');
    expect(formatAgo(0, 130)).toBe('2 min ago');
    expect(splitFactSource('8 TOPS (ti.com/product/TDA4VM)')).toEqual({
      text: '8 TOPS',
      source: 'ti.com/product/TDA4VM',
    });
    expect(splitFactSource('no source')).toEqual({ text: 'no source', source: null });
  });
});

describe('math', () => {
  it('wraps and interpolates angles along the short way', () => {
    expect(wrapAngle(3 * Math.PI)).toBeCloseTo(Math.PI);
    expect(lerpAngle(Math.PI - 0.1, -Math.PI + 0.1, 0.5)).toBeCloseTo(Math.PI);
  });

  it('damps toward a target independently of frame rate', () => {
    const once = damp(0, 1, 4, 0.1);
    const twice = damp(damp(0, 1, 4, 0.05), 1, 4, 0.05);
    expect(once).toBeCloseTo(twice);
    expect(clamp(5, 0, 1)).toBe(1);
    expect(quantile([1, 2, 3, 4], 0.5)).toBe(2.5);
  });
});

describe('geometry2d', () => {
  const square: [number, number][] = [
    [0, 0],
    [2, 0],
    [2, 2],
    [0, 2],
  ];

  it('measures polygons', () => {
    expect(signedArea(square)).toBe(4);
    expect(centroid(square)).toEqual([1, 1]);
    expect(boundsOf(square)).toEqual({ minX: 0, minY: 0, maxX: 2, maxY: 2 });
    expect(pointInPolygon([1, 1], square)).toBe(true);
    expect(pointInPolygon([3, 1], square)).toBe(false);
    expect(distanceToSegment([1, 1], [0, 0], [2, 0])).toBe(1);
  });

  it('offsets polygons outward for either winding', () => {
    const grown = offsetPolygon(square, 0.5);
    expect(grown[0]?.[0]).toBeCloseTo(-0.5);
    expect(grown[0]?.[1]).toBeCloseTo(-0.5);
    const cw = [...square].reverse();
    expect(signedArea(offsetPolygon(cw, 0.5))).toBeCloseTo(-9);
  });
});

describe('color and random', () => {
  it('mixes colours', () => {
    expect(mixHex('#000000', '#ffffff', 0.5)).toBe('#808080');
    expect(withAlpha('#ff0000', 0.5)).toBe('rgba(255, 0, 0, 0.5)');
  });

  it('is deterministic per seed', () => {
    const a = seededRandom(42);
    const b = seededRandom(42);
    expect([a(), a(), a()]).toEqual([b(), b(), b()]);
    expect(hashString('bed')).toBe(hashString('bed'));
    expect(hashString('bed')).not.toBe(hashString('bad'));
  });
});
