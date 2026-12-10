import { describe, expect, it } from 'vitest';
import { rampColor, remapDepth, remapSegmentation, SEG_COLORS } from './imageRemap';

const px = (...values: number[]) => new Uint8ClampedArray(values.flatMap((v) => [v, v, v, 255]));

describe('remapSegmentation', () => {
  it('paints each class id in its colour', () => {
    const data = px(5, 1, 9);
    remapSegmentation(data, [
      { id: 1, name: 'floor' },
      { id: 5, name: 'person' },
    ]);
    expect(Array.from(data.slice(0, 3))).toEqual(SEG_COLORS.person);
    expect(Array.from(data.slice(4, 7))).toEqual(SEG_COLORS.floor);
    expect(Array.from(data.slice(8, 11))).toEqual(SEG_COLORS.none);
  });
});

describe('remapDepth', () => {
  it('keeps "no surface" dark and ramps near to far', () => {
    const data = px(0, 10, 20);
    remapDepth(data);
    expect(Array.from(data.slice(0, 3))).toEqual([8, 8, 12]);
    expect(data[4]).toBeGreaterThan(data[8] ?? 0);
    expect(rampColor(0)).toEqual([255, 196, 110]);
    expect(rampColor(1)[2]).toBeGreaterThan(150);
  });
});
