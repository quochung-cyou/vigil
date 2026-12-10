import type { ReactNode } from 'react';
import styles from './Panel.module.css';

export interface PanelProps {
  title?: ReactNode;
  /** Right-aligned header content (a badge, a link). */
  aside?: ReactNode;
  className?: string;
  children?: ReactNode;
  /** Accessible name when there is no visible title. */
  label?: string;
}

/** A glassy panel floating over the 3D twin. */
export function Panel({ title, aside, className, children, label }: PanelProps) {
  return (
    <section className={[styles.panel, className].filter(Boolean).join(' ')} aria-label={label}>
      {title || aside ? (
        <header className={styles.header}>
          {title ? <h2 className={styles.title}>{title}</h2> : <span />}
          {aside}
        </header>
      ) : null}
      {children}
    </section>
  );
}
