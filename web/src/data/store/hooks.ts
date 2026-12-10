/** React hooks over the feed, playback and selection stores. */
import { useStoreWithEqualityFn } from 'zustand/traditional';
import type { AlarmEpisode, WorldFrame } from '@/data/contract';
import type { StaticWorld } from '@/data/feeds/Feed';
import { useFeedStore } from './feedStore';
import { usePlaybackStore } from './playbackStore';
import { focusResidentId } from './selectors';
import { useSelectionStore } from './selectionStore';

export function useWorld(): StaticWorld | null {
  return useFeedStore((s) => s.world);
}

export function useEvents() {
  return useFeedStore((s) => s.events);
}

const NO_EPISODES: readonly AlarmEpisode[] = Object.freeze([]);

/** The room node's alarm episodes in the feed's recording, as it recorded them (data/home/episodes). */
export function useEpisodes(): readonly AlarmEpisode[] {
  return useFeedStore((s) => s.world?.episodes ?? NO_EPISODES);
}

export function useBreathing() {
  return useFeedStore((s) => s.breathing);
}

export function useFeedStatus() {
  return useFeedStore((s) => s.status);
}

/** The resident the dashboard is focused on (selected, or the first one). */
export function useFocusResidentId(): string | null {
  const world = useWorld();
  const selected = useSelectionStore((s) => s.residentId);
  return focusResidentId(world, selected);
}

/**
 * Playback time rounded down to `quantumS`, so a component re-renders only
 * when the rounded value changes (labels at 1 s, charts at 0.5 s …).
 */
export function usePlaybackTime(quantumS = 0): number {
  return usePlaybackStore((s) => (quantumS > 0 ? Math.floor(s.t / quantumS) * quantumS : s.t));
}

/**
 * Derive a value from the world at the current playback time. Re-renders only
 * when `isEqual` says the derived value changed, so selectors should return
 * primitives or small objects compared with `shallow`.
 */
export function useFrameSelector<T>(
  select: (frame: WorldFrame | null, t: number) => T,
  isEqual: (a: T, b: T) => boolean = Object.is,
): T {
  const feed = useFeedStore((s) => s.feed);
  return useStoreWithEqualityFn(
    usePlaybackStore,
    (s) => select(feed ? feed.frameAt(s.t) : null, s.t),
    isEqual,
  );
}
