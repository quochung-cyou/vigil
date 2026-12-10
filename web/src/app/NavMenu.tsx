/**
 * The rail's items and, on a phone, the button that shows them. Below 600 px (a phone in portrait,
 * NavRail.module.css) the rail is a bar across the top: the items open under its menu button as a
 * sheet over the page, every item and group name in full, and close when a page opens, on Escape
 * (focus back on the button) or from the button. From 600 px they are the rail itself and the
 * button is not shown.
 */
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { useLocation } from 'react-router';
import { Icon } from '@/ui/icons/Icon';
import styles from './NavRail.module.css';

export function NavMenu({ children }: { children: ReactNode }) {
  // Open at the location it was opened on: the next page (a new location key) finds it closed.
  const { key } = useLocation();
  const [openAt, setOpenAt] = useState<string | null>(null);
  const open = openAt === key;
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return undefined;
    const onKey = (e: KeyboardEvent) => {
      // Escape in the organisation menu closes that menu only (OrgSwitcher).
      if (e.key !== 'Escape' || (e.target as Element | null)?.closest?.('[role="menu"]')) return;
      setOpenAt(null);
      button.current?.focus();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [open]);
  return (
    <>
      <button
        ref={button}
        type="button"
        className={styles.menuButton}
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpenAt(open ? null : key)}
      >
        <Icon name={open ? 'close' : 'menu'} size={20} />
        <span>Menu</span>
      </button>
      <div id={id} className={styles.items} data-open={open || undefined}>
        {children}
      </div>
    </>
  );
}
