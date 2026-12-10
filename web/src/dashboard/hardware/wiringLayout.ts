/** Box positions for the wiring diagram: supply on top, computers, inputs, outputs below. */
import type { WiringNodeView, WiringView } from '@/data/contract';
import type { LabelFont, TextWidth } from '@/ui/hooks/useTextWidth';
import { BANDS, bandOf } from './wiring';

export interface PlacedNode extends WiringNodeView {
  x: number;
  y: number;
  w: number;
  h: number;
  /** The part's full name in lines that fit the box (wrapLabel). */
  lines: string[];
}

/** The labels' type: WiringDiagram draws them in it, and the layout measures them in it. */
export const LABEL_FONT: LabelFont = { px: 9.5, weight: 600 };
/** From one line of a label to the next. */
export const LINE_H = 11;
/** A label's room inside its box: this far from the box's sides, and from its top and bottom. */
export const PAD_X = 5;
export const PAD_Y = 4;
/** The least box height: two lines of label. */
export const BOX_H = 2 * LINE_H + 2 * PAD_Y;
export const ROW_GAP = 22;
/**
 * The diagram's width where its panel has the room (the floating side column's); a narrower panel
 * lays it out at its own width, as a phone's does (#264: 326 px had been drawn in a panel whose
 * content box is 316 px at 390 px).
 */
export const MAX_WIDTH = 326;
const GAP = 6;
/**
 * Most boxes per row; a band with more wraps onto the next row. Three: a box about 105 px wide
 * holds the longest names in two lines (#260: five a row, 60 px boxes, cut "Safety relay" to
 * "Safety re…" and "Main computer" to "Main comp…").
 */
export const PER_ROW = 3;

/**
 * A label's lines in `room` px: its words in order, each line as many as fit, so the full name is
 * shown. A word of one or two characters stays on the line of the word before it ("× 4", "A + B",
 * "5 V"); a word wider than the room is alone on its line (and wider than its box: the layout
 * probe's `outside` rule finds it).
 */
export function wrapLabel(label: string, room: number, width: TextWidth): string[] {
  const chunks: string[] = [];
  for (const word of label.split(/\s+/).filter(Boolean)) {
    if (chunks.length && word.length <= 2) chunks[chunks.length - 1] += ` ${word}`;
    else chunks.push(word);
  }
  const lines: string[] = [];
  for (const chunk of chunks) {
    const last = lines.at(-1);
    if (last !== undefined && width(`${last} ${chunk}`) <= room)
      lines[lines.length - 1] = `${last} ${chunk}`;
    else lines.push(chunk);
  }
  return lines;
}

export function layoutWiring(
  view: WiringView,
  width: number,
  textWidth: TextWidth,
): { nodes: PlacedNode[]; height: number } {
  const bands: WiringNodeView[][] = BANDS.map(() => []);
  for (const n of view.nodes) bands[bandOf(n)]?.push(n);
  const rows: WiringNodeView[][] = [];
  for (const band of bands) {
    for (let i = 0; i < band.length; i += PER_ROW) rows.push(band.slice(i, i + PER_ROW));
  }
  const w = (width - GAP * (PER_ROW - 1)) / PER_ROW;
  const nodes: PlacedNode[] = [];
  let y = 0;
  for (const row of rows) {
    const labelled = row.map((node) => ({
      node,
      lines: wrapLabel(node.label, w - 2 * PAD_X, textWidth),
    }));
    // A row as tall as its longest label needs, two lines at least.
    const h = Math.max(BOX_H, ...labelled.map((l) => l.lines.length * LINE_H + 2 * PAD_Y));
    const total = w * row.length + GAP * (row.length - 1);
    const x0 = (width - total) / 2;
    labelled.forEach(({ node, lines }, i) => {
      nodes.push({ ...node, x: x0 + i * (w + GAP), y, w, h, lines });
    });
    y += h + ROW_GAP;
  }
  return { nodes, height: rows.length ? y - ROW_GAP : 0 };
}
