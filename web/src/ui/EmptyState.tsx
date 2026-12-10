import type { ReactNode } from 'react';
import { Icon } from './icons/Icon';
import type { IconName } from './icons/glyphs';
import styles from './EmptyState.module.css';

export interface EmptyStateProps {
  icon?: IconName;
  title: string;
  children?: ReactNode;
  /** A developer command, path or raw error: kept behind a "Details" toggle so the
   *  page reads as a product, while the exact text stays one click away. */
  code?: string;
  action?: ReactNode;
  compact?: boolean;
}

export function EmptyState({
  icon = 'info',
  title,
  children,
  code,
  action,
  compact,
}: EmptyStateProps) {
  return (
    <div className={`${styles.empty} ${compact ? styles.compact : ''}`} role="status">
      <span className={styles.icon}>
        <Icon name={icon} size={compact ? 18 : 22} />
      </span>
      <h2 className={styles.title}>{title}</h2>
      {children ? <div className={styles.body}>{children}</div> : null}
      {code ? (
        <details className={styles.details}>
          <summary className={styles.summary}>Details</summary>
          <code className={styles.code}>{code}</code>
        </details>
      ) : null}
      {action ? <div className={styles.action}>{action}</div> : null}
    </div>
  );
}
