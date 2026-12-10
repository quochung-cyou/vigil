/**
 * The data each Demo page opens on, for prefetch.ts: the care home and the
 * resident view play the wing's night (the wing store); a resident's view
 * also plays its apartment's night and perception file (recordingCache,
 * through data/home/apartments, imported only when a resident link is
 * pointed at, so the first page's bundle stays as it was).
 */
import { useWingStore } from '@/data/home/wingStore';
import { prefetchCode, prefetchPage, registerDataPrefetch } from './prefetch';

/** Paths whose page plays the wing (docs/SITE_MAP.md: the care home, the resident view, old links). */
const WING_PAGES = /^\/(t\/demo\/[sa]\/|resident\/|twin|family\/|wing|ward)/;
const RESIDENT = /^\/(?:resident|family)\/([^/?]+)/;

/** Prefetch the simulated home's apartment `siteModelId` (its night and perception file). */
export function prefetchApartmentNight(siteModelId: string): void {
  void import('@/data/home/apartments')
    .then(({ prefetchApartment }) => prefetchApartment(siteModelId))
    .catch(() => {});
}

/**
 * Props for a link to an apartment's view: its page's code and data, and the
 * apartment's own night when the link names the simulated apartment.
 */
export function apartmentLinkProps(path: string, siteModelId: string | null) {
  const go = () => {
    prefetchPage(path);
    if (!siteModelId) return;
    prefetchApartmentNight(siteModelId);
    // The Demo's apartment link redirects to its resident's view: that page's code too.
    prefetchCode('/resident');
  };
  return { onPointerEnter: go, onFocus: go };
}

/** Register the Demo pages' data prefetch (once, from the route table). */
export function registerPagePrefetch(): void {
  registerDataPrefetch((path) => {
    if (!WING_PAGES.test(path)) return;
    useWingStore.getState().load();
    const resident = RESIDENT.exec(path)?.[1];
    const feed = useWingStore.getState().feed;
    if (!resident || !feed) return;
    void Promise.all([feed.load(), import('@/data/home/apartments')])
      .then(([wing, { apartmentOfResident, prefetchApartment }]) => {
        const apartment = apartmentOfResident(wing, decodeURIComponent(resident));
        if (apartment) prefetchApartment(apartment.id);
      })
      .catch(() => {});
  });
}
