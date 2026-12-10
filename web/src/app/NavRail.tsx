import { useEffect } from 'react';
import { NavLink, useLocation } from 'react-router';
import type { TenantView } from '@/data/contract';
import { DEMO_SLUG, liveApi, snapshot } from '@/data/api/session';
import { useResource } from '@/data/api/useResource';
import { Icon } from '@/ui/icons/Icon';
import { alsoActive, demoGroups, orgGroups, type NavGroup } from './navItems';
import { NavMenu } from './NavMenu';
import { OrgSwitcher } from './OrgSwitcher';
import { prefetchCodeWhenIdle, prefetchProps } from './prefetch';
import { useTenantInView } from './tenantInView';
import styles from './NavRail.module.css';

function useDemoGroups(): NavGroup[] {
  const demo = useResource<TenantView>(snapshot, `/api/v1/t/${DEMO_SLUG}`);
  return demoGroups(demo.data?.sites[0]?.id ?? null);
}

function useOrgGroups(slug: string): NavGroup[] {
  const t = useResource<TenantView>(liveApi, `/api/v1/t/${slug}`);
  const first =
    t.data?.sites.flatMap((s) => s.units.flatMap((u) => u.apartments)).find((a) => a.resident)
      ?.resident?.id ?? null;
  return orgGroups(slug, first);
}

function DemoRail() {
  return <Groups groups={useDemoGroups()} />;
}

function OrgRail({ slug }: { slug: string }) {
  return <Groups groups={useOrgGroups(slug)} />;
}

function Groups({ groups }: { groups: readonly NavGroup[] }) {
  const { pathname } = useLocation();
  // The nav's pages' code in idle time, so a click finds it loaded (their data waits for a hover).
  const paths = groups.flatMap((g) => g.items.filter((i) => !i.disabled).map((i) => i.to));
  const key = paths.join(' ');
  useEffect(() => prefetchCodeWhenIdle(key.split(' ')), [key]);
  return groups.map((group) => (
    <div key={group.id} className={styles.group}>
      {group.label ? <span className={styles.groupLabel}>{group.label}</span> : null}
      <ul className={styles.list}>
        {group.items.map((item) => (
          <li key={item.label}>
            {item.disabled ? (
              <span className={`${styles.link} ${styles.disabled}`} title={item.disabled}>
                <Icon name={item.icon} size={20} />
                <span className={styles.label}>{item.label}</span>
              </span>
            ) : (
              <NavLink
                to={item.to}
                end={item.end}
                {...prefetchProps(item.to)}
                className={({ isActive }) =>
                  `${styles.link} ${isActive || alsoActive(item, pathname) ? styles.active : ''}`
                }
              >
                <Icon name={item.icon} size={20} />
                <span className={styles.label}>{item.label}</span>
              </NavLink>
            )}
          </li>
        ))}
      </ul>
    </div>
  ));
}

export function NavRail() {
  const slug = useTenantInView();
  return (
    <nav className={styles.rail} aria-label="Main">
      <NavLink to="/" className={styles.brand} aria-label="Vigil home">
        <svg width="30" height="30" viewBox="0 0 32 32" aria-hidden>
          <circle
            cx="16"
            cy="16"
            r="10.5"
            fill="none"
            stroke="var(--accent-amber)"
            strokeWidth="2.4"
          />
          <circle cx="16" cy="16" r="4" fill="var(--accent-resident)" />
        </svg>
        <span className={styles.wordmark}>Vigil</span>
      </NavLink>
      {slug === null ? null : (
        <NavMenu>
          <OrgSwitcher slug={slug} />
          {slug === DEMO_SLUG ? <DemoRail /> : <OrgRail slug={slug} />}
        </NavMenu>
      )}
    </nav>
  );
}
