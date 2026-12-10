/**
 * What the shared playback bar plays: the time range, the wall clock at
 * t = 0 and the events it marks. By default that is the app's feed (the
 * night episode). A page that plays its own recording (the care-home wing)
 * claims the timeline while it is mounted and releases it on unmount; the
 * playback clock follows the active timeline's range (useFeedBootstrap).
 */
import { create } from 'zustand';
import type { CareEvent } from '@/data/contract';
import type { TimeRange } from '@/data/timeline/clock';

export interface TimelineSource {
  id: string;
  range: TimeRange;
  /** Wall clock (seconds after midnight) at t = 0, or null if unknown. */
  startClockS: number | null;
  /** Events the scrubber marks, ascending in time. */
  events: readonly CareEvent[];
  /** The recording those events are from (`meta.id`), or null if none is loaded. */
  recordingId: string | null;
}

export interface TimelineState {
  /** The feed's timeline. */
  base: TimelineSource;
  /** Pages' claims, newest last; the newest wins. */
  claims: readonly TimelineSource[];
  setBase: (source: TimelineSource) => void;
  /** Make `source` the active timeline; returns the release function. */
  claim: (source: TimelineSource) => () => void;
}

export const FEED_TIMELINE_ID = 'feed';

const EMPTY: TimelineSource = {
  id: FEED_TIMELINE_ID,
  range: { start: 0, end: 0 },
  startClockS: null,
  events: [],
  recordingId: null,
};

export const useTimelineStore = create<TimelineState>()((set) => ({
  base: EMPTY,
  claims: [],
  setBase: (base) => set({ base }),
  claim: (source) => {
    set((s) => ({ claims: [...s.claims, source] }));
    return () => set((s) => ({ claims: s.claims.filter((c) => c !== source) }));
  },
}));

/** The timeline the playback bar shows now. */
export function activeTimeline(s: Pick<TimelineState, 'base' | 'claims'>): TimelineSource {
  return s.claims[s.claims.length - 1] ?? s.base;
}
