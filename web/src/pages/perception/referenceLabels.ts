/** From a reference line to its label, px. */
export const REF_PAD = 4;
/** The least gap between two reference labels, in px (as HBarChart's ticks). */
export const REF_GAP = 8;
/** From one row of reference labels to the next one up, px (their 11 px type and its leading). */
export const REF_ROW = 14;

/** Where a reference label goes: beside its line, on a row of labels counted up from the plot. */
export interface ReferenceSpot {
  side: 'left' | 'right';
  row: number;
}

/**
 * Where each reference label goes, the lines in order across (`px`: the line, `width`: its
 * label's), inside the plot's `left` to `right` edge, so never over the value axis's labels,
 * which end REF_GAP left of the plot (#266: p50's label, left of its line on a phone, had sat
 * straight above the axis's "3,000"). A label goes right of its line, or left of it where it
 * fits there and the next line's label would come closer than REF_GAP (#264: p50 and p95 ran
 * into each other on a phone), or where it fits only there; then on the lowest row on which it
 * comes no closer than REF_GAP to a label already placed.
 */
export function referenceSpots(
  lines: readonly { px: number; width: number }[],
  plot: { left: number; right: number },
): ReferenceSpot[] {
  const placed: { from: number; to: number; row: number }[] = [];
  return lines.map((l, i) => {
    const next = lines[i + 1];
    const fitsLeft = l.px - REF_PAD - l.width >= plot.left;
    const fitsRight = l.px + REF_PAD + l.width <= plot.right;
    const crowdsNext = next !== undefined && l.px + REF_PAD + l.width + REF_GAP > next.px + REF_PAD;
    const side = fitsLeft && (crowdsNext || !fitsRight) ? 'left' : 'right';
    const from = side === 'left' ? l.px - REF_PAD - l.width : l.px + REF_PAD;
    const to = from + l.width;
    let row = 0;
    while (placed.some((p) => p.row === row && from < p.to + REF_GAP && p.from < to + REF_GAP))
      row += 1;
    placed.push({ from, to, row });
    return { side, row };
  });
}
