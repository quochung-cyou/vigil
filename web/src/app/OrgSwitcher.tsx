/**
 * The organisation switcher at the top of the rail: which organisation the
 * pages show. The Demo (a simulated care home, read from its snapshot) and
 * every organisation the signed-in account belongs to (the live service).
 * Choosing one opens its first page: the Demo's care home, or a real
 * organisation's homes (its onboarding while it has no home yet).
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Link, useNavigate } from 'react-router';
import type { TenantView } from '@/data/contract';
import { DEMO_SLUG, snapshot, useSession } from '@/data/api/session';
import { useResource } from '@/data/api/useResource';
import { Icon } from '@/ui/icons/Icon';
import { menuPlace } from './menuPlace';
import styles from './OrgSwitcher.module.css';

/** Up to two letters for the organisation's tile ("Sunrise Care" → "SC"). */
function monogram(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  const letters =
    words.length > 1
      ? `${words[0]?.[0] ?? ''}${words[1]?.[0] ?? ''}`
      : (words[0] ?? '?').slice(0, 2);
  return letters.toUpperCase();
}

/** Where choosing an organisation goes. */
function orgHome(t: Pick<TenantView, 'slug' | 'sites'>): string {
  if (t.slug === DEMO_SLUG) {
    const site = t.sites[0];
    return site ? `/t/${DEMO_SLUG}/s/${site.id}` : `/t/${DEMO_SLUG}`;
  }
  return t.sites.length === 0 ? `/t/${t.slug}/onboarding` : `/t/${t.slug}`;
}

function roleWords(t: TenantView): string {
  if (t.demo) return 'Simulated care home';
  return t.role === 'Admin' ? 'Manager' : (t.role ?? 'Member');
}

export function OrgSwitcher({ slug }: { slug: string }) {
  const tenants = useSession((s) => s.tenants);
  const live = useSession((s) => s.live);
  const me = useSession((s) => s.me);
  const checkLive = useSession((s) => s.checkLive);
  useEffect(() => {
    void checkLive();
  }, [checkLive]);
  const demo = useResource<TenantView>(snapshot, `/api/v1/t/${DEMO_SLUG}`);
  const current: TenantView | null =
    slug === DEMO_SLUG ? demo.data : (tenants.find((t) => t.slug === slug) ?? null);
  const name = current?.name ?? (slug === DEMO_SLUG ? 'Demo' : slug);
  const [open, setOpen] = useState(false);
  const [button, setButton] = useState<HTMLButtonElement | null>(null);
  const menuId = useId();
  const navigate = useNavigate();
  const close = useCallback(() => setOpen(false), []);
  const choose = (t: TenantView) => {
    close();
    void navigate(orgHome(t));
  };
  const options = [...(demo.data ? [demo.data] : []), ...tenants];
  return (
    <div className={styles.switcher}>
      <button
        ref={setButton}
        type="button"
        className={styles.current}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((o) => !o)}
        aria-label={`Organisation: ${name}. Choose another`}
        title={`Organisation: ${name}. Choose another`}
      >
        <span className={styles.tile} data-demo={slug === DEMO_SLUG || undefined}>
          {monogram(name)}
        </span>
        <span className={styles.name}>{slug === DEMO_SLUG ? 'Demo' : name}</span>
        <Icon name="chevronDown" size={14} className={styles.caret} />
      </button>
      {open ? (
        <Menu id={menuId} anchor={button} onClose={close}>
          <p className={styles.menuTitle}>Organisation</p>
          <ul className={styles.options} role="none">
            {options.map((t) => (
              <li key={t.id} role="none">
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={t.slug === slug}
                  className={styles.option}
                  onClick={() => choose(t)}
                >
                  <span className={styles.tile} data-demo={t.demo || undefined}>
                    {monogram(t.name)}
                  </span>
                  <span className={styles.optionText}>
                    <span className={styles.optionName}>{t.name}</span>
                    <span className={styles.optionRole}>{roleWords(t)}</span>
                  </span>
                  {t.slug === slug ? <Icon name="check" size={16} className={styles.tick} /> : null}
                </button>
              </li>
            ))}
          </ul>
          <div className={styles.menuFoot}>
            {live === 'unavailable' ? (
              <>
                <p className={styles.menuNote}>
                  Vigil Cloud is not reachable just now, so only the Demo is here.
                </p>
                <button
                  type="button"
                  role="menuitem"
                  className={styles.footLink}
                  onClick={() => void checkLive()}
                >
                  Try again
                </button>
              </>
            ) : live === 'checking' || live === 'unknown' ? (
              <p className={styles.menuNote}>Connecting to Vigil Cloud…</p>
            ) : (
              <Link role="menuitem" className={styles.footLink} to="/tenants" onClick={close}>
                <Icon name="arrowRight" size={16} />
                {me?.account ? 'Add an organisation' : 'Sign in to your organisation'}
              </Link>
            )}
          </div>
        </Menu>
      ) : null}
    </div>
  );
}

/**
 * The menu, beside the rail (under the switcher on a phone, menuPlace): a portal (the rail scrolls
 * and would clip it), closed by Escape or a click outside.
 */
function Menu({
  id,
  anchor,
  onClose,
  children,
}: {
  id: string;
  anchor: HTMLElement | null;
  onClose: () => void;
  children: React.ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const r = anchor?.getBoundingClientRect() ?? null;
  const at = r ? menuPlace(r, document.documentElement.clientWidth) : null;
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('[role^="menuitem"]')?.focus();
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
        anchor?.focus();
      }
    };
    const down = (e: PointerEvent) => {
      const t = e.target as Node;
      if (!ref.current?.contains(t) && !anchor?.contains(t)) onClose();
    };
    document.addEventListener('keydown', key);
    document.addEventListener('pointerdown', down);
    return () => {
      document.removeEventListener('keydown', key);
      document.removeEventListener('pointerdown', down);
    };
  }, [anchor, onClose]);
  if (!at) return null;
  return createPortal(
    <div
      ref={ref}
      id={id}
      role="menu"
      className={styles.menu}
      style={{ top: at.top, left: at.left }}
    >
      {children}
    </div>,
    document.body,
  );
}
