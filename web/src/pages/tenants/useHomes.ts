/**
 * Homes as the 3D miniature draws them (scene/tenant/careHomes.ts): each
 * apartment's confirmed floor plan, as onboarding stored it, read through the
 * API's shared cache. One hook for the organisation page and onboarding;
 * the lens says how apartments are lit (care state or onboarding progress).
 */
import { useMemo } from 'react';
import type { Layout, SiteView } from '@/data/contract';
import type { Org } from '@/data/api/useOrg';
import { useResources } from '@/data/api/useResource';
import { CARE_LENS, homeModels, LAYOUT_FORMAT, type HomeModel, type Lens } from '@/scene/tenant/careHomes';

export function useHomes(org: Org, sites: readonly SiteView[], lens: Lens = CARE_LENS): HomeModel[] {
  const mapped = useMemo(
    () =>
      sites
        .flatMap((s) => s.units.flatMap((u) => u.apartments))
        .flatMap((a) => (a.map && a.map.format === LAYOUT_FORMAT ? [{ id: a.id, map: a.map.id }] : [])),
    [sites],
  );
  const paths = useMemo(
    () => mapped.map((m) => `/api/v1/t/${org.slug}/maps/${m.map}/document`),
    [mapped, org.slug],
  );
  const docs = useResources<Layout>(org.source, paths, org.version);
  return useMemo(() => {
    const byApartment = new Map<string, Layout>();
    mapped.forEach((m, i) => {
      const d = docs.data[i];
      if (d) byApartment.set(m.id, d);
    });
    return homeModels(sites, byApartment, lens);
  }, [sites, mapped, docs.data, lens]);
}
