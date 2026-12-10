import { useId, useRef, type ReactNode } from 'react';
import { fitTooltip, type TipPlacement } from './tooltipFit';
import styles from './Tooltip.module.css';

export interface TooltipProps {
  content: ReactNode;
  children: ReactNode;
  placement?: TipPlacement;
}

/**
 * A text hint on hover and keyboard focus. It only describes; anything
 * important must also be readable without it. Each time it opens it is
 * fitted inside the box that would clip it (tooltipFit), a frame after the
 * hover or focus lays it out.
 */
export function Tooltip({ content, children, placement = 'top' }: TooltipProps) {
  const id = useId();
  const bubble = useRef<HTMLSpanElement>(null);
  const fit = () =>
    requestAnimationFrame(() => {
      if (bubble.current) fitTooltip(bubble.current, placement);
    });
  return (
    <span className={styles.anchor} aria-describedby={id} onPointerEnter={fit} onFocus={fit}>
      {children}
      <span
        ref={bubble}
        id={id}
        role="tooltip"
        className={styles.bubble}
        data-placement={placement}
      >
        {content}
      </span>
    </span>
  );
}
