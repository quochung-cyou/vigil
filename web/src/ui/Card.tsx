import type { ReactNode } from 'react';
import styles from './Card.module.css';

export interface CardProps {
  title?: ReactNode;
  /** Small caps label above the title; use sparingly. */
  eyebrow?: string;
  /** One line under the title. */
  subtitle?: ReactNode;
  /** Controls aligned to the right of the header. */
  actions?: ReactNode;
  padding?: 'none' | 'md' | 'lg';
  className?: string;
  children?: ReactNode;
  as?: 'section' | 'article' | 'div';
}

/** An opaque surface for dashboard content. */
export function Card({
  title,
  eyebrow,
  subtitle,
  actions,
  padding = 'md',
  className,
  children,
  as: Tag = 'section',
}: CardProps) {
  const hasHeader = Boolean(title ?? eyebrow ?? actions);
  return (
    <Tag className={[styles.card, styles[padding], className].filter(Boolean).join(' ')}>
      {hasHeader ? (
        <header className={styles.header}>
          <div className={styles.heading}>
            {eyebrow ? <span className="eyebrow">{eyebrow}</span> : null}
            {title ? <h2 className={styles.title}>{title}</h2> : null}
            {subtitle ? <p className={styles.subtitle}>{subtitle}</p> : null}
          </div>
          {actions ? <div className={styles.actions}>{actions}</div> : null}
        </header>
      ) : null}
      {children}
    </Tag>
  );
}
