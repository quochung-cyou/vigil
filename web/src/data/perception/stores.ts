/**
 * Loading the perception files. The scores load once; the per-frame
 * perception follows the recording the twin plays (vigil_record writes
 * `<id>_perception.json` beside `<id>.json`, and its measured timing,
 * `<id>_perception_timing.json`, beside that) and is used only when the file
 * says it belongs to that recording. A missing file is a normal state
 * ("absent": a live feed or a recording rendered without the camera model).
 */
import { useEffect } from 'react';
import { create, useStore, type StoreApi } from 'zustand';
import type { PerceptionRecording, PerceptionTiming } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { jsonBody } from '@/data/feeds/jsonBody';
import {
  createRecordingCache,
  recordingCache,
  recordingKey,
  type RecordingCache,
} from '@/data/feeds/recordingCache';
import { siteFile, siteRecordingName } from '@/data/feeds/siteFiles';
import { createManifestStore, type ManifestStatus } from '@/data/renders/manifestStore';
import { useFeedStore } from '@/data/store/feedStore';
import { parsePerceptionRecording } from './recording';
import { parsePerceptionScores } from './scores';
import { parsePerceptionTiming } from './timing';

export const SCORES_URL = 'perception/report.json';

export const usePerceptionScoresStore = createManifestStore(parsePerceptionScores);

/** Start loading the scores (once) and return their state. */
export function usePerceptionScores() {
  const state = usePerceptionScoresStore();
  const load = state.load;
  useEffect(() => {
    void load(assetUrl(SCORES_URL));
  }, [load]);
  return state;
}

/**
 * The perception file beside a recording: `<id>_perception.json`, gzipped
 * (`.json.gz`) for an apartment of a home run, as vigil_wing_record writes it.
 */
export function perceptionUrlFor(recordingId: string, homeRun = false): string {
  return assetUrl(`recordings/${recordingId}_perception.json${homeRun ? '.gz' : ''}`);
}

/** The timing file beside it: `<id>_perception_timing.json` (vigil-wing output::perception_timing_file). */
export function perceptionTimingUrlFor(recordingId: string, homeRun = false): string {
  return assetUrl(`recordings/${recordingId}_perception_timing.json${homeRun ? '.gz' : ''}`);
}

/** sha256 the site manifest lists for the site file at `url`, or null when it lists none. */
async function manifestSha256(url: string): Promise<string | null> {
  const name = siteRecordingName(url);
  // A manifest that cannot be read makes the file unlisted: it is then read, not cached.
  return name ? ((await siteFile(name).catch(() => null))?.sha256 ?? null) : null;
}

export interface PerceptionFileDeps {
  fetchImpl?: (url: string) => Promise<Response>;
  sha256Of?: (url: string) => Promise<string | null>;
  cache?: RecordingCache;
}

/**
 * The perception file at `url`, parsed, or null when the site has none (404,
 * or the SPA's HTML page). Cached for the session (recordingCache) under the
 * same rule as every site recording: its URL and the sha256 the manifest
 * lists, so after a data update the new file is read, never an old copy
 * beside the new night. A file the manifest does not list is read each time.
 * Absence is not remembered: a 404 (a deploy in progress) is asked again on
 * the next load.
 */
export function perceptionFile(
  url: string,
  deps: PerceptionFileDeps = {},
): Promise<PerceptionRecording | null> {
  return siteJsonFile(url, parsePerceptionRecording, deps);
}

/** Timing files are small: a cache of their own, so one never pushes a parsed night out. */
const timingCache = createRecordingCache(2);

/** The timing file at `url`, parsed, or null when the site has none (as `perceptionFile`). */
export function perceptionTimingFile(
  url: string,
  deps: PerceptionFileDeps = {},
): Promise<PerceptionTiming | null> {
  return siteJsonFile(url, parsePerceptionTiming, { cache: timingCache, ...deps });
}

async function siteJsonFile<T>(
  url: string,
  parse: (data: unknown) => T,
  {
    fetchImpl = (u) => fetch(u),
    sha256Of = manifestSha256,
    cache = recordingCache,
  }: PerceptionFileDeps,
): Promise<T | null> {
  const load = async () => {
    const response = await fetchImpl(url);
    const type = response.headers.get('content-type') ?? '';
    if (response.status === 404 || type.includes('text/html')) return null;
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return parse(await jsonBody(response));
  };
  const sha = await sha256Of(url);
  if (!sha) return load();
  const key = recordingKey(url, sha);
  const p = cache.get(key, load);
  const value = await p;
  if (value === null) cache.forget(key, p);
  return value;
}

interface FileState<T> {
  url: string | null;
  status: ManifestStatus;
  value: T | null;
  error: string | null;
  /** Load `url` unless it is already the current one. */
  load: (url: string) => Promise<void>;
}

/** One site file at a time, the latest asked for: `fetchFile` gives it, or null when absent. */
function createFileStore<T>(fetchFile: (url: string) => Promise<T | null>) {
  return create<FileState<T>>()((set, get) => ({
    url: null,
    status: 'idle',
    value: null,
    error: null,
    load: async (url) => {
      if (get().url === url) return;
      set({ url, status: 'loading', value: null, error: null });
      const current = () => get().url === url;
      try {
        const value = await fetchFile(url);
        if (!current()) return;
        set(value ? { status: 'ready', value } : { status: 'absent' });
      } catch (error) {
        if (current())
          set({ status: 'error', error: error instanceof Error ? error.message : String(error) });
      }
    },
  }));
}

export const usePerceptionRecordingStore = createFileStore((url) => perceptionFile(url));
export const usePerceptionTimingStore = createFileStore((url) => perceptionTimingFile(url));

type Loaded<T> = Pick<FileState<T>, 'status' | 'value' | 'error'>;

/** `state` for recording `id`: a loaded file that names another recording is an error. */
function checkedFor<T extends { recording: string }>(
  id: string | null,
  state: Loaded<T>,
  what: string,
): Loaded<T> {
  if (!id) return { status: 'idle', value: null, error: null };
  if (state.status !== 'ready' || !state.value)
    return { status: state.status, value: null, error: state.error };
  if (state.value.recording !== id)
    return {
      status: 'error',
      value: null,
      error: `${what} is for "${state.value.recording}", not "${id}"`,
    };
  return { status: 'ready', value: state.value, error: null };
}

export interface WorldPerception {
  status: ManifestStatus;
  /** Null unless loaded and written for the recording being played. */
  recording: PerceptionRecording | null;
  error: string | null;
}

/** The checked state for a recording id and the loaded file. */
export function perceptionFor(id: string | null, state: WorldPerception): WorldPerception {
  const loaded = { status: state.status, value: state.recording, error: state.error };
  const c = checkedFor(id, loaded, 'the perception file');
  return { status: c.status, recording: c.value, error: c.error };
}

/** `store`'s file for the recording the twin plays, at `urlFor` (loaded on first use). */
function useWorldFile<T>(
  store: StoreApi<FileState<T>>,
  urlFor: (recordingId: string, homeRun: boolean) => string,
): { id: string | null; state: Loaded<T> } {
  const id = useFeedStore((s) => s.world?.meta.id ?? null);
  const homeRun = useFeedStore((s) => Boolean(s.world?.meta.apartment));
  const load = useStore(store, (s) => s.load);
  const status = useStore(store, (s) => s.status);
  const value = useStore(store, (s) => s.value);
  const error = useStore(store, (s) => s.error);
  useEffect(() => {
    if (id) void load(urlFor(id, homeRun));
  }, [id, homeRun, load, urlFor]);
  return { id, state: { status, value, error } };
}

/** The camera perception of the recording the twin plays (loads it on first use). */
export function useWorldPerception(): WorldPerception {
  const { id, state } = useWorldFile(usePerceptionRecordingStore, perceptionUrlFor);
  return perceptionFor(id, { status: state.status, recording: state.value, error: state.error });
}

export interface WorldPerceptionTiming {
  status: ManifestStatus;
  /** Null unless loaded and written for the recording being played. */
  timing: PerceptionTiming | null;
  error: string | null;
}

/** The measured timing of that perception, frame for frame (loads it on first use). */
export function useWorldPerceptionTiming(): WorldPerceptionTiming {
  const { id, state } = useWorldFile(usePerceptionTimingStore, perceptionTimingUrlFor);
  const c = checkedFor(id, state, 'the perception timing file');
  return { status: c.status, timing: c.value, error: c.error };
}
