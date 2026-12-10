/**
 * The organisation the page in view belongs to: the route's `:tenant`.
 * Pages outside an organisation (System, Hardware, Physics, Perception, the
 * resident view) are the Demo's, except the few that come before any
 * organisation (a pairing link, an invitation: route handle `outsideOrg`),
 * which are no one's (null). The rail and the top bar both follow it.
 */
import { useMatches } from 'react-router';
import { DEMO_SLUG } from '@/data/api/session';

/** The route's parameter `name`, innermost match first. */
export function useRouteParam(name: string): string | null {
  const matches = useMatches();
  for (let i = matches.length - 1; i >= 0; i--) {
    const v = matches[i]?.params[name];
    if (v) return v;
  }
  return null;
}

export function useTenantInView(): string | null {
  const matches = useMatches();
  const tenant = useRouteParam('tenant');
  if (tenant) return tenant;
  const outside = matches.some(
    (m) => (m.handle as { outsideOrg?: boolean } | undefined)?.outsideOrg,
  );
  return outside ? null : DEMO_SLUG;
}
