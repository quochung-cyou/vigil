import { describe, expect, it } from 'vitest';
import { REF_GAP, REF_PAD, referenceSpots } from './referenceLabels';

/** A plot wide enough on both sides that neither edge decides. */
const WIDE = { left: -1000, right: 1000 };
/** "p50 48 ms" and "p95 125 ms" in the 11 px reference type, about. */
const P50 = 52;
const P95 = 58;

/**
 * The night histogram's lines as ColumnChart places them in a chart `width` px wide: 35 bins of
 * 10 ms from 20 ms over the plot between 40 px from the left and 12 px from the right, p50 at
 * 48.3 ms and p95 at 124.5 ms (public/recordings' night timing file).
 */
function night(width: number) {
  const slot = (width - 52) / 35;
  const at = (ms: number) => Math.round(40 + ((ms - 20) / 10) * slot) + 0.5;
  return {
    lines: [
      { px: at(48.3), width: P50 },
      { px: at(124.5), width: P95 },
    ],
    plot: { left: 40, right: width - 12 },
  };
}

/** Each label's span across, as ColumnChart draws it. */
function spans(lines: { px: number; width: number }[], plot: { left: number; right: number }) {
  return referenceSpots(lines, plot).map((s, i) => {
    const l = lines[i] as { px: number; width: number };
    const from = s.side === 'left' ? l.px - REF_PAD - l.width : l.px + REF_PAD;
    return { ...s, from, to: from + l.width };
  });
}

describe('reference line labels', () => {
  it('go right of their line, and left of it where the next label would come within 8 px', () => {
    // p50 and p95 far apart, as on a desktop's histogram.
    const apart = [
      { px: 100, width: 52 },
      { px: 240, width: 52 },
    ];
    expect(referenceSpots(apart, WIDE)).toEqual([
      { side: 'right', row: 0 },
      { side: 'right', row: 0 },
    ]);
    // 40 px apart (#264): p50's label would run into p95's, and it fits left of its line.
    const close = [
      { px: 100, width: 52 },
      { px: 140, width: 52 },
    ];
    expect(referenceSpots(close, WIDE)).toEqual([
      { side: 'left', row: 0 },
      { side: 'right', row: 0 },
    ]);
    // 8 px between them is enough; 7 is not.
    const at = (px: number) => [
      { px: 0, width: 52 },
      { px, width: 52 },
    ];
    expect(referenceSpots(at(60), WIDE).map((s) => s.side)).toEqual(['right', 'right']);
    expect(referenceSpots(at(59), WIDE).map((s) => s.side)).toEqual(['left', 'right']);
    expect(referenceSpots([], WIDE)).toEqual([]);
  });

  it('stay inside the plot: off its left edge, the next label goes up a row instead (#266)', () => {
    // Left of its line, p50's label would start 34.5 px past the plot's left edge, over the
    // value axis's "3,000"; it stays right of its line, and p95's goes up a row.
    for (const width of [316, 288]) {
      const { lines, plot } = night(width);
      const got = spans(lines, plot);
      expect(got.map(({ side, row }) => ({ side, row }))).toEqual([
        { side: 'right', row: 0 },
        { side: 'right', row: 1 },
      ]);
      for (const s of got) {
        // At least REF_GAP clear of the axis's labels, which end REF_GAP left of the plot.
        expect(s.from).toBeGreaterThanOrEqual(plot.left);
        expect(s.to).toBeLessThanOrEqual(plot.right);
      }
    }
    // A line near the plot's right edge takes its label left of it.
    expect(referenceSpots([{ px: 290, width: P95 }], { left: 40, right: 304 })).toEqual([
      { side: 'left', row: 0 },
    ]);
  });

  it('stay on one row where they have the room, as on a desktop', () => {
    // 636 px: the histogram's width at 1600 px (its p50 and p95 lines 127 px apart).
    const { lines, plot } = night(636);
    const got = spans(lines, plot);
    expect(got.map(({ side, row }) => ({ side, row }))).toEqual([
      { side: 'right', row: 0 },
      { side: 'right', row: 0 },
    ]);
    expect((got[1]?.from ?? 0) - (got[0]?.to ?? 0)).toBeGreaterThanOrEqual(REF_GAP);
  });
});
