import { describe, expect, it } from 'vitest';
import { mapTransform } from './mapTransform';

describe('mapTransform', () => {
  const tf = mapTransform({ minX: 0, minY: 0, maxX: 8, maxY: 4 }, 420, 220, 10);

  it('fits the bounds with padding and keeps the aspect', () => {
    expect(tf.scale).toBeCloseTo(50);
    expect(tf.toPx([0, 0])).toEqual([10, 210]);
    expect(tf.toPx([8, 4])).toEqual([410, 10]);
  });

  it('puts north up', () => {
    expect(tf.toPx([0, 4])[1]).toBeLessThan(tf.toPx([0, 0])[1]);
  });
});
