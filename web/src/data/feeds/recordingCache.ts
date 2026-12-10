/**
 * One cache of parsed site recordings for the session: going back to an
 * apartment (or its perception file) never downloads, inflates or parses it
 * again. Keyed by URL and the sha256 the file must have, so a copy from
 * another run is never served under the same name. Concurrent loads of one
 * key share a promise; a failed load is forgotten (the next one retries).
 * The parsed data is treated as immutable by every reader, and is deep-frozen
 * in dev and test builds (lib/freeze), so a write to it throws there.
 *
 * Bounded: the most recently used RECORDING_CACHE_SIZE entries are kept (a
 * parsed apartment night is a few MB of JS objects).
 */
import { deepFreeze } from '@/lib/freeze';

/** Parsed recordings kept [D]: an apartment, its perception file, and the last two visited. */
export const RECORDING_CACHE_SIZE = 4;

export function createRecordingCache(size = RECORDING_CACHE_SIZE) {
  const entries = new Map<string, Promise<unknown>>();
  const loading = new Set<Promise<unknown>>();
  return {
    /** True while `key`'s load is still in flight (a view joining it waits for its bytes). */
    pending(key: string): boolean {
      const p = entries.get(key);
      return p !== undefined && loading.has(p);
    },
    /** The value of `load()` for `key`, loaded once while it stays cached. */
    get<T>(key: string, load: () => Promise<T>): Promise<T> {
      const hit = entries.get(key) as Promise<T> | undefined;
      if (hit) {
        // Most recently used last.
        entries.delete(key);
        entries.set(key, hit);
        return hit;
      }
      const p = import.meta.env.DEV ? load().then(deepFreeze) : load();
      entries.set(key, p);
      loading.add(p);
      p.then(
        () => loading.delete(p),
        () => {
          loading.delete(p);
          if (entries.get(key) === p) entries.delete(key);
        },
      );
      while (entries.size > size) {
        const oldest = entries.keys().next().value;
        if (oldest === undefined) break;
        entries.delete(oldest);
      }
      return p;
    },
    has(key: string): boolean {
      return entries.has(key);
    },
    /** Drop `key` if it still holds `promise` (a result not worth keeping, e.g. "absent"). */
    forget(key: string, promise: Promise<unknown>): void {
      if (entries.get(key) === promise) entries.delete(key);
    },
  };
}

/** A recording cache (createRecordingCache). */
export type RecordingCache = ReturnType<typeof createRecordingCache>;

/** The app's cache (recordings by URL and expected sha256). */
export const recordingCache = createRecordingCache();

/** Cache key of a recording: its URL and the sha256 its JSON must have (none: any content). */
export function recordingKey(url: string, sha256?: string): string {
  return sha256 ? `${url}#sha256=${sha256}` : url;
}
