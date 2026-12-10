import type { ReactNode } from 'react';
import styles from './PageLayout.module.css';

export interface PageLayoutProps {
  /** Small caps line above the heading (used sparingly). */
  eyebrow?: string;
  heading: ReactNode;
  /** One or two sentences under the heading. */
  lead?: ReactNode;
  /** Right side of the header: filters, selectors, badges. */
  actions?: ReactNode;
  children: ReactNode;
  /** The page's content is up (screenshots wait for it); false while it still loads. */
  ready?: boolean;
}

/** The frame for scrolling dashboard pages: a header and a vertical stack of sections. */
export function PageLayout({
  eyebrow,
  heading,
  lead,
  actions,
  children,
  ready = true,
}: PageLayoutProps) {
  return (
    <div className={styles.page} data-page-ready={ready ? 'true' : undefined}>
      <header className={styles.header}>
        <div className={styles.heading}>
          {eyebrow ? <span className="eyebrow">{eyebrow}</span> : null}
          <h2 className={styles.title}>{heading}</h2>
          {lead ? <p className={styles.lead}>{lead}</p> : null}
        </div>
        {actions ? <div className={styles.actions}>{actions}</div> : null}
      </header>
      <div className={styles.body}>{children}</div>
    </div>
  );
}

/** A responsive grid row of equal or weighted columns inside a page. */
export function PageGrid({
  children,
  columns = 'auto',
}: {
  children: ReactNode;
  columns?: 'auto' | '2-1' | '1-1' | '1-2' | '3';
}) {
  return (
    <div className={styles.grid} data-columns={columns}>
      {children}
    </div>
  );
}
