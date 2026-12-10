import type { ReactNode } from 'react';
import { StatusIcon } from './icons/StatusIcon';
import type { Tone } from './status';
import styles from './Badge.module.css';

export interface BadgeProps {
  /** Status tone: always shown as an icon next to the text label. */
  tone?: Tone;
  /** Show the status icon (default true when a status tone is given). */
  icon?: boolean;
  children: ReactNode;
  size?: 'sm' | 'md';
  title?: string;
}

/** A label pill. Text stays in ink colours; the tone tints the icon and the wash. */
export function Badge({ tone = 'neutral', icon, children, size = 'md', title }: BadgeProps) {
  const showIcon = icon ?? tone !== 'neutral';
  return (
    <span className={`${styles.badge} ${styles[size]}`} data-tone={tone} title={title}>
      {showIcon ? <StatusIcon tone={tone} size={size === 'sm' ? 12 : 14} /> : null}
      <span className={styles.label}>{children}</span>
    </span>
  );
}
