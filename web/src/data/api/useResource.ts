/**
 * Read one API resource into a component. Results are cached per source
 * and path, so several components reading the same view share one request;
 * `version` (from the change feed) forces a fresh read when the tenant's
 * data changed. While a newer read is under way, the last result for the
 * same path stays on screen.
 */
import { useCallback, useEffect, useState } from 'react';
import type { ApiSource } from './source';

const cache = new Map<string, { version: string; promise: Promise<unknown> }>();

export interface Resource<T> {
  data: T | null;
  error: Error | null;
  loading: boolean;
  reload: () => void;
}

interface Result<T> {
  /** The read this result answers (path, version, reload count). */
  key: string;
  path: string;
  data: T | null;
  error: Error | null;
}

function asError(error: unknown): Error {
  return error instanceof Error ? error : new Error(String(error));
}

/** One read per source, path and version, shared by every reader; a failed read is retried next time. */
function cachedRead<T>(source: ApiSource, path: string, version: string): Promise<T> {
  const cacheKey = `${source.kind} ${path}`;
  let entry = cache.get(cacheKey);
  if (!entry || entry.version !== version) {
    const promise = source.get<T>(path);
    promise.catch(() => {
      if (cache.get(cacheKey)?.promise === promise) cache.delete(cacheKey);
    });
    entry = { version, promise };
    cache.set(cacheKey, entry);
  }
  return entry.promise as Promise<T>;
}

export interface Resources<T> {
  /** One entry per path, in order; null while loading or when that read failed. */
  data: (T | null)[];
  error: Error | null;
  loading: boolean;
}

/** Read several resources of one kind (e.g. every apartment's timeline in a site). */
export function useResources<T>(
  source: ApiSource,
  paths: readonly string[],
  version = 0,
): Resources<T> {
  const joined = paths.join('\n');
  const key = `${source.kind} ${version} ${joined}`;
  const [result, setResult] = useState<{ key: string; data: (T | null)[]; error: Error | null }>();
  useEffect(() => {
    const list = joined === '' ? [] : joined.split('\n');
    let alive = true;
    void Promise.allSettled(list.map((p) => cachedRead<T>(source, p, `${version} 0`))).then(
      (settled) => {
        if (!alive) return;
        const failed = settled.find((s) => s.status === 'rejected');
        setResult({
          key,
          data: settled.map((s) => (s.status === 'fulfilled' ? s.value : null)),
          error: failed ? asError(failed.reason) : null,
        });
      },
    );
    return () => {
      alive = false;
    };
  }, [key, joined, source, version]);
  const current = result?.key === key ? result : null;
  return {
    data: current?.data ?? paths.map(() => null),
    error: current?.error ?? null,
    loading: current === null,
  };
}

export function useResource<T>(source: ApiSource, path: string | null, version = 0): Resource<T> {
  const [bump, setBump] = useState(0);
  const reload = useCallback(() => setBump((b) => b + 1), []);
  const [result, setResult] = useState<Result<T> | null>(null);
  const key = path === null ? null : `${source.kind} ${path} ${version} ${bump}`;

  useEffect(() => {
    if (key === null || path === null) return;
    let alive = true;
    cachedRead<T>(source, path, `${version} ${bump}`).then(
      (data) => {
        if (alive) setResult({ key, path, data, error: null });
      },
      (error: unknown) => {
        if (alive) setResult({ key, path, data: null, error: asError(error) });
      },
    );
    return () => {
      alive = false;
    };
  }, [key, path, source, version, bump]);

  if (key === null) return { data: null, error: null, loading: false, reload };
  const current = result?.key === key ? result : null;
  const stale = result?.path === path ? result : null;
  return {
    data: current?.data ?? stale?.data ?? null,
    error: current?.error ?? null,
    loading: current === null,
    reload,
  };
}

/** Forget every cached read (after an action that changed data). */
export function invalidateAll(): void {
  cache.clear();
}
