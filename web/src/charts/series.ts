/**
 * Categorical series colours in their fixed order. A chart uses at most three
 * series; the slot follows the entity (estimate is always slot 1, truth slot 2),
 * never its rank.
 */
export type SeriesSlot = 1 | 2 | 3;

export function seriesColor(slot: SeriesSlot): string {
  return `var(--viz-series-${slot})`;
}

/** Line widths: the primary estimate at 2 px, a reference series thinner. */
export const LINE_WIDTH = { primary: 2, reference: 1.25 } as const;
