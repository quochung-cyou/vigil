import type { ReactNode } from 'react';
import { Icon } from '@/ui/icons/Icon';
import styles from './InfoHint.module.css';

export interface InfoHintProps {
  /** Accessible name of the button. */
  label: string;
  children: ReactNode;
  /** Side the bubble opens to (keep it on screen for panels on that edge). */
  placement?: 'left' | 'right';
}

/** A small focusable info dot that reveals details on hover or focus. */
export function InfoHint({ label, children, placement = 'left' }: InfoHintProps) {
  return (
    <span className={styles.hint}>
      <button type="button" className={styles.button} aria-label={label}>
        <Icon name="info" size={14} />
      </button>
      <span className={styles.bubble} role="tooltip" data-placement={placement}>
        {children}
      </span>
    </span>
  );
}
