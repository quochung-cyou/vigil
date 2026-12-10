/**
 * The stage kit's insets contract: the screen space that panels cover around
 * a full-bleed scene, measured from the page's own layout (StageLayout) and
 * never guessed per page. StageCameraRig and LabelLayer read it when a page
 * passes no explicit `insets`, so the subject and its labels sit in the free
 * area whatever the panels, the top bar or the playback bar measure today.
 */
import { createContext, useContext } from 'react';
import type { ScreenInsets } from './insets';

/** A layout box in page pixels (getBoundingClientRect). */
export interface LayoutBox {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface StageObstacles {
  /** The stage: the box the scene canvas fills. */
  stage: LayoutBox;
  /** The scene's free frame: below the top bar and above the playback bar (StageLayout's frame). */
  overlay: LayoutBox;
  /** The side columns of panels, when the page has them. */
  left?: LayoutBox | null;
  right?: LayoutBox | null;
  /** Corner slots (title, chips, legend). Each lowers the top edge (or raises the
   *  bottom edge) only where it overlaps the span between the columns. */
  top?: readonly (LayoutBox | null)[];
  bottom?: readonly (LayoutBox | null)[];
}

export type StageInsets = Required<ScreenInsets>;

/** Space kept between a panel and the subject, px [D]: the layout's own gap (--space-3). */
export const STAGE_INSET_GAP = 12;

const empty = (b: LayoutBox) => b.right <= b.left || b.bottom <= b.top;

/**
 * Insets (whole pixels) from the boxes of the stage and what floats over it. Pure. A column or
 * slot counts only where it lies over the stage: below StageLayout's breakpoint the panels stack
 * under the scene, and the scene keeps only the bars' insets.
 */
export function measuredInsets(o: StageObstacles, gap = STAGE_INSET_GAP): StageInsets {
  const s = o.stage;
  const over = (b: LayoutBox | null | undefined): b is LayoutBox =>
    b !== null &&
    b !== undefined &&
    !empty(b) &&
    b.right > s.left &&
    b.left < s.right &&
    b.bottom > s.top &&
    b.top < s.bottom;
  const left = over(o.left) ? Math.max(0, o.left.right - s.left + gap) : 0;
  const right = over(o.right) ? Math.max(0, s.right - o.right.left + gap) : 0;
  const spanL = s.left + left;
  const spanR = s.right - right;
  const overlapsSpan = (b: LayoutBox) => over(b) && b.right > spanL && b.left < spanR;
  let top = Math.max(0, o.overlay.top - s.top);
  for (const b of o.top ?? []) if (b && overlapsSpan(b)) top = Math.max(top, b.bottom - s.top + gap);
  let bottom = Math.max(0, s.bottom - o.overlay.bottom);
  for (const b of o.bottom ?? [])
    if (b && overlapsSpan(b)) bottom = Math.max(bottom, s.bottom - b.top + gap);
  return {
    top: Math.round(top),
    right: Math.round(right),
    bottom: Math.round(bottom),
    left: Math.round(left),
  };
}

export function sameInsets(a: StageInsets | null, b: StageInsets): boolean {
  return (
    a !== null && a.top === b.top && a.right === b.right && a.bottom === b.bottom && a.left === b.left
  );
}

/** Provided by StageLayout around its scene; null outside one. */
export const StageInsetsContext = createContext<StageInsets | null>(null);

/** The measured insets of the stage this scene sits in, or undefined outside a StageLayout. */
export function useStageInsets(): StageInsets | undefined {
  return useContext(StageInsetsContext) ?? undefined;
}
