import type { IconName } from '@/ui/icons/glyphs';

export interface NavItem {
  to: string;
  label: string;
  icon: IconName;
  /** Match nested paths too (e.g. /resident/:id). */
  end?: boolean;
  /** Other path prefixes that count as this page (the resident view has several routes). */
  alsoActive?: readonly string[];
  /** Shown but not a link yet, with this reason as its tooltip. */
  disabled?: string;
}

export interface NavGroup {
  /**
   * The Demo shows its care home, the resident view opened from it, and the
   * inside of the product; a real organisation shows its operational pages.
   */
  id: 'demo' | 'inside' | 'org';
  /** Shown above the group; empty when the switcher above already names it. */
  label: string;
  items: readonly NavItem[];
}

/**
 * The Demo's own pages: the care home and the inside of the product
 * (docs/SITE_MAP.md). The resident view opens from the care home (each
 * apartment), never from the nav (the owner's decision, 2026-11-12). No
 * onboarding and no operational pages: the Demo is a replayed night,
 * already set up.
 *
 * `site` comes from the Demo's snapshot; until it has loaded the care home
 * is shown without a link.
 */
export function demoGroups(site: string | null): NavGroup[] {
  const loading = 'Opening the Demo home';
  return [
    {
      id: 'demo',
      label: 'Demo home',
      items: [
        {
          to: site ? `/t/demo/s/${site}` : '/t/demo/s',
          label: 'Care home',
          icon: 'wing',
          // The resident view is opened from here, so it counts as this page.
          alsoActive: ['/t/demo/a/', '/twin', '/resident', '/family'],
          disabled: site ? undefined : loading,
        },
      ],
    },
    {
      id: 'inside',
      label: 'Inside',
      items: [
        { to: '/system', label: 'System', icon: 'devices' },
        { to: '/hardware', label: 'Hardware', icon: 'hardware' },
        { to: '/perception', label: 'Perception', icon: 'eye' },
        { to: '/physics', label: 'Physics', icon: 'physics' },
      ],
    },
  ];
}

/**
 * A real organisation's operational pages. Insights are per resident, so
 * the item opens the first resident's; with no resident yet it says so.
 */
export function orgGroups(slug: string, firstResident: string | null): NavGroup[] {
  return [
    {
      id: 'org',
      // The organisation switcher right above names it.
      label: '',
      items: [
        { to: `/t/${slug}`, label: 'Homes', icon: 'ward', end: true },
        { to: `/t/${slug}/staff`, label: 'Staff app', icon: 'bell' },
        { to: `/t/${slug}/onboarding`, label: 'Onboarding', icon: 'robot' },
        {
          to: firstResident ? `/t/${slug}/r/${firstResident}/insights` : `/t/${slug}/r`,
          label: 'Insights',
          icon: 'chart',
          alsoActive: [`/t/${slug}/r/`],
          disabled: firstResident ? undefined : 'Insights appear once a resident is admitted',
        },
      ],
    },
  ];
}

/** Is `pathname` one of the item's pages? (NavLink handles `to`; this adds `alsoActive`.) */
export function alsoActive(item: NavItem, pathname: string): boolean {
  return (item.alsoActive ?? []).some((p) =>
    p.endsWith('/') ? pathname.startsWith(p) : pathname === p || pathname.startsWith(`${p}/`),
  );
}
