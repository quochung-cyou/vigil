import { describe, expect, it } from 'vitest';
import { designGeometry } from './designFixture';
import { robotDimensions } from './robotDimensions';
import { shellRadiusAt } from './shell';

const dims = robotDimensions(designGeometry);

describe('shellRadiusAt', () => {
  it('is the base radius on the body and shrinks over the dome', () => {
    expect(shellRadiusAt(dims, 0.1)).toBeCloseTo(0.23);
    expect(shellRadiusAt(dims, dims.bodyTop)).toBeCloseTo(0.23);
    const mid = shellRadiusAt(dims, (dims.bodyTop + dims.baseHeight) / 2);
    expect(mid).toBeLessThan(0.23);
    expect(mid).toBeGreaterThan(0);
    expect(shellRadiusAt(dims, dims.baseHeight)).toBe(0);
  });

  it('is continuous at the seam', () => {
    expect(shellRadiusAt(dims, dims.bodyTop + 1e-6)).toBeCloseTo(dims.baseRadius, 4);
  });
});
