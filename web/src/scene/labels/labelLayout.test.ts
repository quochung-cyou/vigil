import { describe, expect, it } from 'vitest';
import { labelArrays, placeLabels, type LabelArrays, type LabelViewport } from './labelLayout';

const view: LabelViewport = {
  width: 1600,
  height: 1000,
  insetTop: 60,
  insetRight: 320,
  insetBottom: 0,
  insetLeft: 360,
  leader: 18,
  gap: 4,
};

function fill(a: LabelArrays, i: number, x: number, y: number, priority = 0, pinned = false) {
  a.anchorX[i] = x;
  a.anchorY[i] = y;
  a.width[i] = 120;
  a.height[i] = 24;
  a.priority[i] = priority;
  a.pinned[i] = pinned ? 1 : 0;
  a.active[i] = 1;
}

function overlap(a: LabelArrays, i: number, j: number): boolean {
  return (
    (a.x[i] ?? 0) < (a.x[j] ?? 0) + (a.width[j] ?? 0) &&
    (a.x[i] ?? 0) + (a.width[i] ?? 0) > (a.x[j] ?? 0) &&
    (a.y[i] ?? 0) < (a.y[j] ?? 0) + (a.height[j] ?? 0) &&
    (a.y[i] ?? 0) + (a.height[i] ?? 0) > (a.y[j] ?? 0)
  );
}

describe('placeLabels', () => {
  it('never overlaps two shown labels, even with every anchor on one point', () => {
    const a = labelArrays(12);
    for (let i = 0; i < 12; i++) fill(a, i, 800, 500, i % 3);
    const shown = placeLabels(a, 12, view);
    expect(shown).toBeGreaterThan(0);
    expect(shown).toBeLessThanOrEqual(6); // six slots around one point
    for (let i = 0; i < 12; i++)
      for (let j = i + 1; j < 12; j++)
        if ((a.slot[i] ?? 0) >= 0 && (a.slot[j] ?? 0) >= 0) expect(overlap(a, i, j)).toBe(false);
  });

  it('places higher priority labels first; the least important give way', () => {
    const a = labelArrays(8);
    for (let i = 0; i < 8; i++) fill(a, i, 800, 500, i === 7 ? 10 : 0);
    placeLabels(a, 8, view);
    expect(a.slot[7]).toBe(0); // the important one gets the first slot
    expect(a.slot[6]).toBe(-1); // last low-priority one has no room left
  });

  it('keeps labels out of the panel insets', () => {
    const a = labelArrays(1);
    fill(a, 0, 1270, 70); // near the right panel and the top bar
    placeLabels(a, 1, view);
    expect(a.slot[0]).toBeGreaterThanOrEqual(0);
    expect((a.x[0] ?? 0) + (a.width[0] ?? 0)).toBeLessThanOrEqual(view.width - view.insetRight);
    expect(a.y[0] ?? 0).toBeGreaterThanOrEqual(view.insetTop);
  });

  it('shows a pinned label even without a free slot', () => {
    const a = labelArrays(7);
    for (let i = 0; i < 7; i++) fill(a, i, 800, 500, 5);
    a.priority[6] = 0;
    a.pinned[6] = 1;
    placeLabels(a, 7, view);
    expect(a.slot[6]).toBe(0);
  });

  it('skips inactive labels (behind the camera or off screen)', () => {
    const a = labelArrays(2);
    fill(a, 0, 800, 500);
    fill(a, 1, 800, 500);
    a.active[1] = 0;
    expect(placeLabels(a, 2, view)).toBe(1);
    expect(a.slot[1]).toBe(-1);
  });
});
