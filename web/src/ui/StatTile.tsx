import type { ReactNode } from 'react';
import styles from './StatTile.module.css';

export interface StatDelta {
  /** Signed, formatted text, e.g. "+0.3 vs truth". */
  text: string;
  direction: 'up' | 'down' | 'flat';
  /** Whether this direction is good news (sets the arrow tone). */
  favourable: boolean | null;
}

export interface StatTileProps {
  /** Sentence case, no trailing colon. */
  label: string;
  value: ReactNode;
  unit?: string;
  delta?: StatDelta;
  /** Optional sparkline or other small trend graphic. */
  trend?: ReactNode;
  footnote?: ReactNode;
  size?: 'md' | 'lg';
}

const ARROW: Record<StatDelta['direction'], string> = { up: '↑', down: '↓', flat: '→' };

export function StatTile({
  label,
  value,
  unit,
  delta,
  trend,
  footnote,
  size = 'md',
}: StatTileProps) {
  const tone =
    delta?.favourable === null || delta === undefined
      ? 'neutral'
      : delta.favourable
        ? 'good'
        : 'critical';
  return (
    <div className={`${styles.tile} ${styles[size]}`}>
      <span className={styles.label}>{label}</span>
      <div className={styles.valueRow}>
        <span className={styles.value}>{value}</span>
        {unit ? <span className={styles.unit}>{unit}</span> : null}
      </div>
      {delta ? (
        <span className={styles.delta}>
          <span className={styles.arrow} data-tone={tone} aria-hidden>
            {ARROW[delta.direction]}
          </span>
          {delta.text}
        </span>
      ) : null}
      {trend ? <div className={styles.trend}>{trend}</div> : null}
      {footnote ? <span className={styles.footnote}>{footnote}</span> : null}
    </div>
  );
}
