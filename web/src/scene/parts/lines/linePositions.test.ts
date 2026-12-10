import { Vector3 } from 'three';
import { describe, expect, it } from 'vitest';
import { flatPositions, pointsKey, writeSegments } from './linePositions';

describe('pointsKey', () => {
  it('is equal for equal coordinates, whatever the point type or array identity', () => {
    const a = pointsKey([
      [0, 1, 2],
      [3, 4, 5],
    ]);
    const b = pointsKey([new Vector3(0, 1, 2), new Vector3(3, 4, 5)]);
    expect(a).toBe(b);
  });

  it('changes when a coordinate moves by more than 0.1 mm', () => {
    expect(pointsKey([[0, 0, 0]])).not.toBe(pointsKey([[0.0002, 0, 0]]));
    expect(pointsKey([[0, 0, 0]])).toBe(pointsKey([[0.00001, 0, 0]]));
  });
});

describe('flatPositions', () => {
  it('flattens tuples and vectors', () => {
    expect(flatPositions([[1, 2, 3], new Vector3(4, 5, 6)])).toEqual([1, 2, 3, 4, 5, 6]);
  });
});

describe('writeSegments', () => {
  const poly = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0]);

  it('writes a polyline as start/end pairs', () => {
    const out = new Float32Array(12);
    expect(writeSegments(out, poly, 3)).toBe(2);
    expect([...out]).toEqual([0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1, 0]);
  });

  it('writes nothing for fewer than two points', () => {
    const out = new Float32Array(12);
    expect(writeSegments(out, poly, 1)).toBe(0);
    expect(writeSegments(out, poly, 0)).toBe(0);
  });

  it('clamps to the output capacity and to the points given', () => {
    expect(writeSegments(new Float32Array(6), poly, 3)).toBe(1);
    expect(writeSegments(new Float32Array(60), poly, 50)).toBe(2);
  });
});
