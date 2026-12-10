/**
 * Real loading progress for the stage loader: bytes downloaded (streamed
 * from the response body, against Content-Length when the server sends it)
 * and the parse step after it. Loaders call trackedFetch / trackParse; the
 * StageLoader shows what is in flight. Nothing is estimated: without a
 * Content-Length the loader shows bytes so far, not a percentage.
 */
import { create } from 'zustand';

export type LoadPhase = 'download' | 'parse' | 'done' | 'error';

export interface LoadItem {
  /** What is loading, for people ("Night recording"). */
  label: string;
  phase: LoadPhase;
  loaded: number;
  /** Bytes expected, or null when the server does not say. */
  total: number | null;
  /**
   * A prefetch nobody waits for yet: counted, but kept out of the loaders
   * until a view that needs it joins (promote), which then shows the bytes
   * already received and every later one.
   */
  background?: boolean;
}

interface LoadProgressState {
  items: Record<string, LoadItem>;
  /** Keys a view waits for: a background load of one of them is shown. */
  wanted: Record<string, true>;
  update(key: string, item: LoadItem): void;
  clear(key: string): void;
  /** A view waits for `key`: show its load (in flight or still to start). */
  promote(key: string): void;
}

export const useLoadProgress = create<LoadProgressState>((set) => ({
  items: {},
  wanted: {},
  update: (key, item) =>
    set((s) => ({
      items: { ...s.items, [key]: s.wanted[key] ? { ...item, background: false } : item },
    })),
  clear: (key) =>
    set((s) => {
      const items = { ...s.items };
      const wanted = { ...s.wanted };
      delete items[key];
      delete wanted[key];
      return { items, wanted };
    }),
  promote: (key) =>
    set((s) => {
      const item = s.items[key];
      return {
        wanted: { ...s.wanted, [key]: true },
        items: item?.background ? { ...s.items, [key]: { ...item, background: false } } : s.items,
      };
    }),
}));

/** Progress updates per second at most [D]: enough for a smooth bar, cheap on 9 MB files. */
const MAX_UPDATES_PER_S = 20;

/**
 * fetch(url) that streams the body and reports progress under `key`.
 * Returns the whole body; the caller parses it inside trackParse.
 */
export async function trackedFetch(
  url: string,
  key: string,
  label: string,
  fetchImpl: typeof fetch = fetch,
  { background = false }: { background?: boolean } = {},
): Promise<{ response: Response; bytes: Uint8Array }> {
  // A background load stays so until promoted (a view joined it); every update keeps that.
  const report = (item: Omit<LoadItem, 'label' | 'background'>) => {
    const s = useLoadProgress.getState();
    s.update(key, { label, ...item, background: s.items[key]?.background ?? background });
  };
  report({ phase: 'download', loaded: 0, total: null });
  try {
    const response = await fetchImpl(url);
    const header = response.headers.get('content-length');
    const total = header !== null && /^\d+$/.test(header) ? Number(header) : null;
    if (!response.body) {
      const bytes = new Uint8Array(await response.arrayBuffer());
      report({ phase: 'download', loaded: bytes.length, total });
      return { response, bytes };
    }
    const reader = response.body.getReader();
    const chunks: Uint8Array[] = [];
    let loaded = 0;
    let lastReport = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      chunks.push(value);
      loaded += value.length;
      const now = performance.now();
      if (now - lastReport > 1000 / MAX_UPDATES_PER_S) {
        lastReport = now;
        report({ phase: 'download', loaded, total });
      }
    }
    const bytes = new Uint8Array(loaded);
    let at = 0;
    for (const c of chunks) {
      bytes.set(c, at);
      at += c.length;
    }
    report({ phase: 'download', loaded, total });
    return { response, bytes };
  } catch (error) {
    report({ phase: 'error', loaded: 0, total: null });
    throw error;
  }
}

/** Runs the parse step of a tracked load, then marks it done (and clears it). */
export async function trackParse<T>(key: string, parse: () => T | Promise<T>): Promise<T> {
  const item = useLoadProgress.getState().items[key];
  if (item) useLoadProgress.getState().update(key, { ...item, phase: 'parse' });
  try {
    const value = await parse();
    useLoadProgress.getState().clear(key);
    return value;
  } catch (error) {
    if (item) useLoadProgress.getState().update(key, { ...item, phase: 'error' });
    throw error;
  }
}

/** Sum of the in-flight loads a view waits for, for one progress bar (background prefetches left out). */
export function loadSummary(items: Record<string, LoadItem>): {
  count: number;
  loaded: number;
  total: number | null;
  phase: LoadPhase | null;
  label: string | null;
} {
  const list = Object.values(items).filter((i) => i.phase !== 'done' && !i.background);
  if (list.length === 0) return { count: 0, loaded: 0, total: null, phase: null, label: null };
  const loaded = list.reduce((s, i) => s + i.loaded, 0);
  const known = list.every((i) => i.total !== null);
  const total = known ? list.reduce((s, i) => s + (i.total ?? 0), 0) : null;
  const phase = list.some((i) => i.phase === 'error')
    ? 'error'
    : list.some((i) => i.phase === 'download')
      ? 'download'
      : 'parse';
  // Every kind in flight is named ("The care home night and the people"), not only the first.
  const [first, ...rest] = [...new Set(list.map((i) => i.label))];
  const label = first
    ? [first, ...rest.map((l) => l.charAt(0).toLowerCase() + l.slice(1))].join(' and ')
    : null;
  return { count: list.length, loaded, total, phase, label };
}
