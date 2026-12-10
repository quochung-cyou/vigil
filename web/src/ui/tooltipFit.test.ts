import { describe, expect, it } from 'vitest';
import { fitBubble, shiftInto, TIP_EDGE, TIP_GAP, type Box } from './tooltipFit';

/** A stage 400 by 300 px at the viewport's top left, its overflow hidden. */
const STAGE: Box = { left: 0, top: 0, right: 400, bottom: 300 };
/** A 28 px icon button, and its bubble 120 by 24 px centred over it, `x` px from the left. */
function over(x: number): { anchor: Box; bubble: Box } {
  const anchor = { left: x, top: 200, right: x + 28, bottom: 228 };
  const mid = x + 14;
  return {
    anchor,
    bubble: { left: mid - 60, right: mid + 60, top: 200 - TIP_GAP - 24, bottom: 200 - TIP_GAP },
  };
}

describe('a tooltip fitted inside the box that would clip it', () => {
  it('stays where it is when it fits', () => {
    const { anchor, bubble } = over(180);
    expect(fitBubble(bubble, anchor, STAGE, 'top')).toEqual({ placement: 'top', dx: 0, dy: 0 });
  });

  it("moves along the stage's edge into it, 4 px from the edge (#259: the first layer button's)", () => {
    // Centred on a button 6 px from the stage's left edge, the bubble starts 40 px before it.
    const left = over(6);
    expect(fitBubble(left.bubble, left.anchor, STAGE, 'top')).toEqual({
      placement: 'top',
      dx: 40 + TIP_EDGE,
      dy: 0,
    });
    const right = over(366);
    const fit = fitBubble(right.bubble, right.anchor, STAGE, 'top');
    expect(right.bubble.right + fit.dx).toBe(STAGE.right - TIP_EDGE);
  });

  it('opens on the other side where it would run past the edge it opens towards', () => {
    // A button at the stage's top: the bubble above it would start 30 px above the stage.
    const anchor = { left: 180, top: 2, right: 208, bottom: 30 };
    const bubble = { left: 134, right: 254, top: 2 - TIP_GAP - 24, bottom: 2 - TIP_GAP };
    expect(fitBubble(bubble, anchor, STAGE, 'top')).toEqual({ placement: 'bottom', dx: 0, dy: 0 });
    // No room below either: it stays above, as it was asked.
    const flat = { ...STAGE, bottom: 40 };
    expect(fitBubble(bubble, anchor, flat, 'top').placement).toBe('top');
    // A bubble to the left of a button at the stage's left edge opens to its right.
    const side = { left: 4, top: 100, right: 32, bottom: 128 };
    const leftOf = { left: 4 - TIP_GAP - 90, right: 4 - TIP_GAP, top: 102, bottom: 126 };
    expect(fitBubble(leftOf, side, STAGE, 'left')).toEqual({ placement: 'right', dx: 0, dy: 0 });
  });

  it("moves along the edge one that opens on the other side, measured as a DOMRect is (#259: the first layer button's, low on a phone's scrolled stage)", () => {
    // Sides as getters, as a DOMRect's: a spread of it copies none of them.
    class Rect implements Box {
      constructor(private readonly at: [number, number, number, number]) {}
      get left() {
        return this.at[0];
      }
      get top() {
        return this.at[1];
      }
      get right() {
        return this.at[2];
      }
      get bottom() {
        return this.at[3];
      }
    }
    // A button 6 px from the left, 12 px above the stage's bottom: below it does not fit.
    const anchor = { left: 6, top: 260, right: 34, bottom: 288 };
    const below = new Rect([-40, 288 + TIP_GAP, 80, 288 + TIP_GAP + 24]);
    expect(fitBubble(below, anchor, STAGE, 'bottom')).toEqual({
      placement: 'top',
      dx: 40 + TIP_EDGE,
      dy: 0,
    });
    // Two lines, 40 px high, left of a button in the stage's top left corner and centred on it,
    // the bubble starts 4 px above the stage: it opens to the button's right, moved down.
    const button = { left: 4, top: 2, right: 32, bottom: 30 };
    const side = new Rect([4 - TIP_GAP - 90, -4, 4 - TIP_GAP, 36]);
    expect(fitBubble(side, button, STAGE, 'left')).toEqual({
      placement: 'right',
      dx: 0,
      dy: 4 + TIP_EDGE,
    });
  });

  it('keeps the start of one wider than the room in it', () => {
    const anchor = { left: 180, top: 200, right: 208, bottom: 228 };
    const wide = { left: -56, right: 444, top: 168, bottom: 192 };
    expect(fitBubble(wide, anchor, STAGE, 'top').dx).toBe(TIP_EDGE + 56);
  });

  it("moves a tick's bubble across into the shell, near either end of the bar (#259)", () => {
    // A 300 px bubble centred on ticks 20 px and 370 px from the left of a 390 px shell.
    expect(shiftInto(20 - 150, 20 + 150, TIP_EDGE, 390 - TIP_EDGE)).toBe(134);
    expect(shiftInto(370 - 150, 370 + 150, TIP_EDGE, 390 - TIP_EDGE)).toBe(-134);
    expect(shiftInto(100, 300, TIP_EDGE, 390 - TIP_EDGE)).toBe(0);
  });
});
