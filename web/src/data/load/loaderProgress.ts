/**
 * A three.js loader's downloads in the stage loader (loadProgress): the
 * loader's own progress events (bytes received; three's FileLoader streams
 * the body), against the size the file is known to have when the server
 * sends no Content-Length (a compressed transfer). Only the URLs a describer
 * names are reported; the rest load as before.
 */
import { useLoadProgress } from './loadProgress';

/** What a URL is, for people, and its size in bytes when known (a manifest's). */
export type Describe = (url: string) => { label: string; bytes: number | null } | null;

interface Loader<T, E> {
  load(
    url: string,
    onLoad: (data: T) => void,
    onProgress?: (event: ProgressEvent) => void,
    onError?: (error: E) => void,
  ): unknown;
}

/** Progress updates per second per file at most [D] (as trackedFetch). */
const MAX_UPDATES_PER_S = 20;

const describers = new Set<Describe>();
const wrapped = new WeakSet<object>();

function describe(url: string) {
  for (const d of describers) {
    const what = d(url);
    if (what) return what;
  }
  return null;
}

/**
 * Report `loader`'s loads of the URLs `describer` names. Safe to call on
 * every load (a loader is wrapped once; a describer is added once).
 */
export function trackLoaderProgress<T, E>(loader: Loader<T, E>, describer: Describe): void {
  describers.add(describer);
  if (wrapped.has(loader)) return;
  wrapped.add(loader);
  const load = loader.load.bind(loader);
  loader.load = (url, onLoad, onProgress, onError) => {
    const what = describe(url);
    if (!what) return load(url, onLoad, onProgress, onError);
    const key = `loader:${url}`;
    const { label } = what;
    useLoadProgress
      .getState()
      .update(key, { label, phase: 'download', loaded: 0, total: what.bytes });
    let last = 0;
    return load(
      url,
      (data) => {
        useLoadProgress.getState().clear(key);
        onLoad(data);
      },
      (event) => {
        const now = performance.now();
        if (now - last > 1000 / MAX_UPDATES_PER_S) {
          last = now;
          const total = event.lengthComputable ? event.total : what.bytes;
          useLoadProgress
            .getState()
            .update(key, { label, phase: 'download', loaded: event.loaded, total });
        }
        onProgress?.(event);
      },
      (error) => {
        useLoadProgress.getState().update(key, { label, phase: 'error', loaded: 0, total: null });
        onError?.(error);
      },
    );
  };
}
