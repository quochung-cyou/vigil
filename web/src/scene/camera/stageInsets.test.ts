import { describe, expect, it } from 'vitest';
import { measuredInsets, sameInsets, STAGE_INSET_GAP, type LayoutBox } from './stageInsets';

const box = (left: number, top: number, right: number, bottom: number): LayoutBox => ({
  left,
  top,
  right,
  bottom,
});

// The Physics page at 1600 x 1000: the 80 px nav rail, a 1520 x 1000 stage,
// the overlay below the 60 px top bar and above the playback bar, two 360 px
// columns and a row of chips at the top right.
const stage = box(80, 0, 1600, 1000);
const overlay = box(100, 72, 1580, 896);
const left = box(100, 128, 460, 896);
const right = box(1220, 128, 1580, 896);
const chips = box(860, 72, 1580, 100);

describe('measuredInsets', () => {
  it('reserves the columns, the top bar, the chips and the playback bar', () => {
    const insets = measuredInsets({ stage, overlay, left, right, top: [chips] });
    expect(insets.left).toBe(460 - 80 + STAGE_INSET_GAP);
    expect(insets.right).toBe(1600 - 1220 + STAGE_INSET_GAP);
    expect(insets.top).toBe(100 + STAGE_INSET_GAP);
    expect(insets.bottom).toBe(1000 - 896);
  });

  it('ignores a corner slot that sits over a column, not over the free span', () => {
    const title = box(100, 72, 440, 120);
    const insets = measuredInsets({ stage, overlay, left, right, top: [title] });
    expect(insets.top).toBe(72);
  });

  it('a bottom-left legend raises the bottom only where it reaches the free span', () => {
    const legend = box(100, 820, 700, 896);
    const insets = measuredInsets({ stage, overlay, left, bottom: [legend] });
    expect(insets.bottom).toBe(1000 - 820 + STAGE_INSET_GAP);
  });

  it('a page without columns or slots reserves only the bars', () => {
    expect(measuredInsets({ stage, overlay })).toEqual({ top: 72, right: 0, bottom: 104, left: 0 });
  });

  it('below the breakpoint, the panels stacked under the scene reserve nothing on it', () => {
    // 760 x 1000: the scene is the stage's top half, the panels scroll below it.
    const scene = box(80, 0, 760, 448);
    const frame = box(100, 72, 740, 448);
    const insets = measuredInsets({
      stage: scene,
      overlay: frame,
      left: box(100, 520, 740, 1400),
      right: box(100, 1412, 740, 2100),
      top: [box(100, 460, 740, 508)],
      bottom: [box(100, 2112, 740, 2160)],
    });
    expect(insets).toEqual({ top: 72, right: 0, bottom: 0, left: 0 });
  });

  it('skips empty boxes (a slot not rendered yet)', () => {
    const insets = measuredInsets({ stage, overlay, right: box(0, 0, 0, 0), top: [null] });
    expect(insets.right).toBe(0);
  });
});

describe('sameInsets', () => {
  it('compares by value, so the context keeps one object while nothing moves', () => {
    const a = { top: 1, right: 2, bottom: 3, left: 4 };
    expect(sameInsets(a, { ...a })).toBe(true);
    expect(sameInsets(a, { ...a, left: 5 })).toBe(false);
    expect(sameInsets(null, a)).toBe(false);
  });
});
