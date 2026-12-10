/**
 * What the product reported for one care home, as it stood at an instant:
 * per apartment the room node's state, its open call and the breathing
 * estimates so far, and every call of the site. Read from the API shapes
 * (`data/api/playback`), the same for a live organisation (at = now) and for
 * the Demo's replayed night (at = the playback instant).
 */
import { useMemo } from 'react';
import type {
  AlarmView,
  ApartmentTimeline,
  ApartmentView,
  BreathingPoint,
  ResidentStatusCard,
  SiteView,
} from '@/data/contract';
import {
  alarmsAt,
  breathingUntil,
  isOpen,
  stateAt,
  type AlarmNow,
  type StateAt,
} from '@/data/api/playback';
import type { Org } from '@/data/api/useOrg';
import { useResource, useResources } from '@/data/api/useResource';

export interface ApartmentNow {
  apartment: ApartmentView;
  state: StateAt | null;
  /** The apartment's open call at that instant. */
  call: AlarmNow | null;
  /** The room node's insights card, when it sends one (live only: cards have no history). */
  card: ResidentStatusCard | null;
  /** Every estimate of the night, and how many were sent by the instant. */
  breathing: readonly BreathingPoint[];
  breathingSoFar: number;
}

export interface SiteNow {
  units: { id: string; name: string; apartments: ApartmentNow[] }[];
  /** Calls raised by the instant, latest first. */
  calls: AlarmNow[];
  loading: boolean;
  error: Error | null;
}

export function useSiteNow(org: Org, site: SiteView, at: number, live: boolean): SiteNow {
  const t = `/api/v1/t/${org.slug}`;
  const apartments = useMemo(() => site.units.flatMap((u) => u.apartments), [site]);
  const paths = useMemo(() => apartments.map((a) => `${t}/apartments/${a.id}`), [apartments, t]);
  const alarms = useResource<AlarmView[]>(org.source, `${t}/sites/${site.id}/alarms`, org.version);
  const cards = useResource<ResidentStatusCard[]>(
    org.source,
    live ? `${t}/sites/${site.id}/status` : null,
    org.version,
  );
  const timelines = useResources<ApartmentTimeline>(org.source, paths, org.version);

  return useMemo(() => {
    const calls = alarmsAt(alarms.data ?? [], at);
    const cardOf = new Map((cards.data ?? []).map((c) => [c.apartmentId, c]));
    const byId = new Map(
      apartments.map((a, i) => {
        const tl = timelines.data[i];
        const breathing = tl?.breathing ?? [];
        const now: ApartmentNow = {
          apartment: a,
          state: tl ? stateAt(tl.events, at) : null,
          call: calls.find((c) => c.alarm.apartmentId === a.id && isOpen(c)) ?? null,
          card: cardOf.get(a.id) ?? null,
          breathing,
          breathingSoFar: breathingUntil(breathing, at).length,
        };
        return [a.id, now];
      }),
    );
    return {
      units: site.units.map((u) => ({
        id: u.id,
        name: u.name,
        apartments: u.apartments.flatMap((a) => byId.get(a.id) ?? []),
      })),
      calls,
      loading: alarms.loading || timelines.loading,
      error: alarms.error ?? timelines.error,
    };
  }, [alarms, cards.data, timelines, apartments, site.units, at]);
}
