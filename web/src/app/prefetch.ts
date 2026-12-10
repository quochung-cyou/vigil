/**
 * Prefetch a page before it is opened: its route's code (the lazy chunk and
 * the chunks it imports) and the data it opens on, when a viewer points at
 * or focuses a link to it, and the nav's pages' code in idle time once the
 * first page is on screen. Both land in the caches the page itself reads
 * (the module graph; the wing store, recordingCache), so the page then
 * finds them there: nothing is shown from a prefetch, it only starts the
 * same loads earlier.
 */
import { matchRoutes, type RouteObject } from 'react-router';
import { onIdle } from '@/lib/idle';

let routes: RouteObject[] = [];
const started = new Set<unknown>();
const dataPrefetchers: ((path: string) => void)[] = [];

/** The route table (routes.tsx registers its own at load). */
export function registerRoutes(table: RouteObject[]): void {
  routes = table;
}

/** A data load to start for paths it recognises (it returns at once for others). */
export function registerDataPrefetch(prefetch: (path: string) => void): void {
  dataPrefetchers.push(prefetch);
}

/** The route code of `path`: every matched route's lazy chunk, each started once. */
export function prefetchCode(path: string): void {
  for (const m of matchRoutes(routes, path.split('?')[0] ?? path) ?? []) {
    const lazy = m.route.lazy;
    if (typeof lazy !== 'function' || started.has(lazy)) continue;
    started.add(lazy);
    // A failed prefetch is not an error: the navigation loads (and reports) it again.
    void (lazy as () => Promise<unknown>)().catch(() => started.delete(lazy));
  }
}

/** Code and data of the page at `path`: on a link's pointer-enter or focus. */
export function prefetchPage(path: string): void {
  prefetchCode(path);
  for (const p of dataPrefetchers) p(path);
}

/** The code of these pages, one per idle period (the nav's, once the first page is entered). */
export function prefetchCodeWhenIdle(paths: readonly string[]): void {
  for (const path of paths) onIdle(() => prefetchCode(path));
}

/** Props for a link that prefetches its page when pointed at or focused. */
export function prefetchProps(path: string) {
  return { onPointerEnter: () => prefetchPage(path), onFocus: () => prefetchPage(path) };
}
