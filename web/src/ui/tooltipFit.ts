/**
 * Where an open bubble goes so that all of it shows: inside the part of the viewport its anchor
 * and the anchor's ancestors leave visible (each one whose overflow is not visible clips what it
 * holds to its padding box), TIP_EDGE px from that box's edges, as wide as the box at most. A
 * Tooltip's bubble past the edge it opens towards opens on the other side of its anchor where it
 * fits there, and moves along that edge into the box (#259: a stage's edge cut the bubbles of the
 * controls and the legend along it); a TipBubble centred on a point (a playback bar's tick) moves
 * across into it (#259: past the app shell's edge on a phone, near the bar's ends).
 */
export type TipPlacement = 'top' | 'bottom' | 'left' | 'right';

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** From a bubble to the edge of the box that would clip it, px. */
export const TIP_EDGE = 4;
/** From an anchor to its bubble, px (Tooltip.module.css: calc(100% + 8px)). */
export const TIP_GAP = 8;

const OPPOSITE: Record<TipPlacement, TipPlacement> = {
  top: 'bottom',
  bottom: 'top',
  left: 'right',
  right: 'left',
};

/**
 * The placement and the move (dx across, dy down, px) that put `bubble`, drawn now at
 * `placement` beside `anchor`, inside `bound` with TIP_EDGE to spare. Pure. Its boxes may be
 * DOMRects: their sides are read one by one, never spread (a DOMRect's sides are getters, which
 * a spread does not copy: a bubble that opened on the other side then moved along none of it).
 */
export function fitBubble(
  bubble: Box,
  anchor: Box,
  bound: Box,
  placement: TipPlacement,
): { placement: TipPlacement; dx: number; dy: number } {
  const { left, top, right, bottom } = bubble;
  const w = right - left;
  const h = bottom - top;
  const room = {
    left: bound.left + TIP_EDGE,
    top: bound.top + TIP_EDGE,
    right: bound.right - TIP_EDGE,
    bottom: bound.bottom - TIP_EDGE,
  };
  const across = placement === 'top' || placement === 'bottom';
  const at = (p: TipPlacement): Box => {
    if (p === placement) return { left, top, right, bottom };
    if (p === 'top')
      return { left, right, top: anchor.top - TIP_GAP - h, bottom: anchor.top - TIP_GAP };
    if (p === 'bottom')
      return { left, right, top: anchor.bottom + TIP_GAP, bottom: anchor.bottom + TIP_GAP + h };
    if (p === 'left')
      return { top, bottom, left: anchor.left - TIP_GAP - w, right: anchor.left - TIP_GAP };
    return { top, bottom, left: anchor.right + TIP_GAP, right: anchor.right + TIP_GAP + w };
  };
  const fits = (b: Box) =>
    across
      ? b.top >= room.top && b.bottom <= room.bottom
      : b.left >= room.left && b.right <= room.right;
  const side =
    !fits(at(placement)) && fits(at(OPPOSITE[placement])) ? OPPOSITE[placement] : placement;
  const box = at(side);
  return {
    placement: side,
    dx: across ? shiftInto(box.left, box.right, room.left, room.right) : 0,
    dy: across ? 0 : shiftInto(box.top, box.bottom, room.top, room.bottom),
  };
}

/**
 * The move that puts `lo` to `hi` inside `min` to `max`: none when it is inside; one longer
 * than the room keeps its start in it. Pure.
 */
export function shiftInto(lo: number, hi: number, min: number, max: number): number {
  return lo < min ? min - lo : hi > max ? Math.max(min - lo, max - hi) : 0;
}

/** The part of the viewport that `el` and its ancestors leave visible for what `el` holds. */
export function clipBox(el: Element): Box {
  const root = document.documentElement;
  let box: Box = { left: 0, top: 0, right: root.clientWidth, bottom: root.clientHeight };
  for (let a: Element | null = el; a && a !== root; a = a.parentElement) {
    const s = getComputedStyle(a);
    if (s.overflowX === 'visible' && s.overflowY === 'visible') continue;
    const r = a.getBoundingClientRect();
    const pad = {
      left: r.left + parseFloat(s.borderLeftWidth),
      top: r.top + parseFloat(s.borderTopWidth),
      right: r.right - parseFloat(s.borderRightWidth),
      bottom: r.bottom - parseFloat(s.borderBottomWidth),
    };
    box = {
      left: Math.max(box.left, pad.left),
      top: Math.max(box.top, pad.top),
      right: Math.min(box.right, pad.right),
      bottom: Math.min(box.bottom, pad.bottom),
    };
  }
  return box;
}

/**
 * Fits an open bubble (`bubble`, inside its anchor) as fitBubble says, through its
 * data-placement and the --tip-room, --tip-dx and --tip-dy its CSS reads. Nothing while it is
 * not laid out (shut).
 */
export function fitTooltip(bubble: HTMLElement, placement: TipPlacement): void {
  const anchor = bubble.parentElement;
  if (!anchor) return;
  const bound = clipBox(anchor);
  bubble.dataset.placement = placement;
  bubble.style.setProperty(
    '--tip-room',
    `${Math.max(0, bound.right - bound.left - 2 * TIP_EDGE)}px`,
  );
  bubble.style.setProperty('--tip-dx', '0px');
  bubble.style.setProperty('--tip-dy', '0px');
  const r = bubble.getBoundingClientRect();
  if (r.width === 0 && r.height === 0) return;
  const fit = fitBubble(r, anchor.getBoundingClientRect(), bound, placement);
  bubble.dataset.placement = fit.placement;
  bubble.style.setProperty('--tip-dx', `${fit.dx}px`);
  bubble.style.setProperty('--tip-dy', `${fit.dy}px`);
}

/**
 * Fits a bubble centred across on its anchor (TipBubble's `anchor="point"`) into the box that
 * would clip it, through the --tip-room and --tip-dx its CSS reads: moved across only, above or
 * under its anchor as it was asked.
 */
export function fitAcross(bubble: HTMLElement): void {
  const anchor = bubble.parentElement;
  if (!anchor) return;
  const bound = clipBox(anchor);
  bubble.style.setProperty(
    '--tip-room',
    `${Math.max(0, bound.right - bound.left - 2 * TIP_EDGE)}px`,
  );
  bubble.style.setProperty('--tip-dx', '0px');
  const r = bubble.getBoundingClientRect();
  if (r.width === 0 && r.height === 0) return;
  const dx = shiftInto(r.left, r.right, bound.left + TIP_EDGE, bound.right - TIP_EDGE);
  bubble.style.setProperty('--tip-dx', `${dx}px`);
}
