/**
 * A store that loads one optional JSON manifest once. A missing file is a
 * normal state ("absent"), not an error: the site works without generated
 * sensor output (vite preview and static hosts answer a missing file with
 * 404 or with the SPA's index.html).
 */
import { create, type StoreApi, type UseBoundStore } from 'zustand';
import { jsonBody } from '@/data/feeds/jsonBody';

export type ManifestStatus = 'idle' | 'loading' | 'ready' | 'absent' | 'error';

export interface ManifestState<M> {
  status: ManifestStatus;
  manifest: M | null;
  /** Directory the manifest's files are relative to. */
  baseUrl: string;
  /** The manifest URL loaded (or loading). */
  url: string | null;
  error: string | null;
  load: (manifestUrl: string) => Promise<void>;
}

export function createManifestStore<M>(
  parse: (data: unknown) => M,
): UseBoundStore<StoreApi<ManifestState<M>>> {
  return create<ManifestState<M>>()((set, get) => ({
    status: 'idle',
    manifest: null,
    baseUrl: '',
    url: null,
    error: null,
    load: async (manifestUrl) => {
      // Loaded once per URL; another URL (another apartment's stream) replaces it.
      if (get().url === manifestUrl && get().status !== 'idle') return;
      set({
        url: manifestUrl,
        status: 'loading',
        manifest: null,
        error: null,
        baseUrl: manifestUrl.slice(0, manifestUrl.lastIndexOf('/') + 1),
      });
      const current = () => get().url === manifestUrl;
      try {
        const response = await fetch(manifestUrl);
        const type = response.headers.get('content-type') ?? '';
        if (response.status === 404 || type.includes('text/html')) {
          if (current()) set({ status: 'absent' });
          return;
        }
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const manifest = parse(await jsonBody(response));
        if (current()) set({ status: 'ready', manifest });
      } catch (error) {
        if (current())
          set({ status: 'error', error: error instanceof Error ? error.message : String(error) });
      }
    },
  }));
}
