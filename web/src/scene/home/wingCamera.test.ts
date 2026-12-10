import { describe, expect, it } from 'vitest';
import { boxPoints, FRAME_HEIGHT_M } from './wingCamera';

describe('the framed box', () => {
  it('boxes the floor area and the framed height', () => {
    const pts = boxPoints({ min: [0, 0], max: [2, 1] }, 1.6);
    expect(pts).toHaveLength(8);
    expect(Math.max(...pts.map((p) => p[2]))).toBe(1.6);
    expect(Math.min(...pts.map((p) => p[0]))).toBe(0);
    expect(Math.max(...pts.map((p) => p[1]))).toBe(1);
  });

  it('defaults to a standing person with the cut-away walls', () => {
    expect(Math.max(...boxPoints({ min: [0, 0], max: [1, 1] }).map((p) => p[2]))).toBe(FRAME_HEIGHT_M);
  });
});
