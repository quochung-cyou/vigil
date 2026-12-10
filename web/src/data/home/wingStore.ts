/**
 * The wing feed for React: one feed for the app's lifetime (the 9 MB night
 * is fetched once, however often the page is visited), its status mirrored
 * into a store so components subscribe with selectors. The run's night log
 * (data/home/nightLog) loads with it, wherever the wing loads and nowhere
 * else: the false alerts' reasons (dashboard/alarms/falseAlertMarks).
 */
import { useEffect } from 'react';
import { create } from 'zustand';
import type { WingRecording } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { useNightLogStore } from './nightLog';
import { WingFeed, type WingStatus } from './WingFeed';

/** The wing's night, the site's gzip copy (see apartments.ts). */
export const WING_RECORDING = 'recordings/wing_night.json.gz';

export interface WingState {
  feed: WingFeed | null;
  status: WingStatus;
  error: Error | null;
  wing: WingRecording | null;
  /** Start loading (no-op once started). */
  load: () => void;
}

export const useWingStore = create<WingState>()((set, get) => ({
  feed: null,
  status: 'idle',
  error: null,
  wing: null,
  load: () => {
    useNightLogStore.getState().load();
    const existing = get().feed;
    if (existing && existing.status !== 'error') return;
    const feed = new WingFeed(assetUrl(WING_RECORDING));
    set({ feed, status: 'loading', error: null });
    feed.load().then(
      (wing) => set({ status: 'ready', wing }),
      (error: unknown) =>
        set({ status: 'error', error: error instanceof Error ? error : new Error(String(error)) }),
    );
  },
}));

/** Load the wing (once) and return its state. */
export function useWing(): Pick<WingState, 'status' | 'error' | 'wing'> {
  const status = useWingStore((s) => s.status);
  const error = useWingStore((s) => s.error);
  const wing = useWingStore((s) => s.wing);
  useEffect(() => useWingStore.getState().load(), []);
  return { status, error, wing };
}
