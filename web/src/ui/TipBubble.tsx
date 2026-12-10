/**
 * A short text whose full form opens in an in-page bubble on hover and on
 * keyboard focus (role=tooltip, described by aria-describedby). A native
 * title shows neither on touch nor on focus, nor in a screenshot. Lifted from
 * the perception page's score notes (PERCEPTION-V4, b0ddb7e) so every short
 * note with a longer reason uses one bubble.
 *
 * The bubble opens under (or above) the trigger's nearest positioned
 * ancestor, which the caller sets: that box's width bounds the bubble, so it
 * never runs past the caller's column. A trigger that gets no hover of its
 * own (a playback bar's tick, under the bar's range input) is opened by its
 * caller instead (`open`), and a box too small to bound the bubble (that
 * tick) centres it on itself (`anchor="point"`), moved across as it opens into
 * the box that would clip it (tooltipFit).
 */
import { useId, useLayoutEffect, useRef, type ReactNode } from 'react';
import { fitAcross } from './tooltipFit';
import styles from './TipBubble.module.css';

export interface TipBubbleProps {
  /** The full text, in the bubble. */
  tip: string;
  /** The short text, always shown. */
  children: ReactNode;
  /** The trigger's own look (colour, size); the bubble's behaviour is this module's. */
  className?: string;
  /**
   * Focusable itself (the default). Off inside an element that is focusable
   * already (a button): that element shows the bubble on focus through
   * `[data-tip-bubble]` in its own styles.
   */
  focusable?: boolean;
  /** Open above the positioned ancestor rather than under it (near a column's bottom). */
  above?: boolean;
  /** Shown now, whatever the hover and focus (the caller knows the trigger is pointed at). */
  open?: boolean;
  /**
   * 'box' (the default): as wide as the positioned ancestor. 'point': as wide
   * as its text (up to 320 px), centred on that ancestor.
   */
  anchor?: 'box' | 'point';
  /** The bubble's id, when a control elsewhere names it (aria-describedby); its own by default. */
  id?: string;
  /** Data attributes on the trigger, for tests and screenshots. */
  data?: Record<`data-${string}`, string>;
}

export function TipBubble({
  tip,
  children,
  className,
  focusable = true,
  above = false,
  open = false,
  anchor = 'box',
  id: givenId,
  data,
}: TipBubbleProps) {
  const ownId = useId();
  const id = givenId ?? ownId;
  const bubble = useRef<HTMLSpanElement>(null);
  const point = anchor === 'point';
  // A bubble centred on a point is moved across into the box that would clip it as it opens:
  // by its caller (`open`), or a frame after the hover or focus.
  useLayoutEffect(() => {
    if (open && point && bubble.current) fitAcross(bubble.current);
  }, [open, point]);
  const fit = () =>
    requestAnimationFrame(() => {
      if (bubble.current) fitAcross(bubble.current);
    });
  return (
    <span
      className={className ? `${styles.trigger} ${className}` : styles.trigger}
      tabIndex={focusable ? 0 : undefined}
      aria-describedby={id}
      onPointerEnter={point ? fit : undefined}
      onFocus={point ? fit : undefined}
      {...data}
    >
      {children}
      <span
        ref={bubble}
        id={id}
        role="tooltip"
        className={styles.bubble}
        data-tip-bubble={above ? 'above' : 'below'}
        data-anchor={anchor}
        data-open={open || undefined}
      >
        {tip}
      </span>
    </span>
  );
}
