/**
 * Binds a Feed to React. The store holds the feed and mirrors the parts that
 * change (status, world, events, breathing, range) so components can
 * subscribe with selectors and re-render only when their slice changes.
 */
import { create } from 'zustand';
import type { BreathingSample, CareEvent } from '@/data/contract';
import type { Feed, FeedKind, FeedStatus, StaticWorld } from '@/data/feeds/Feed';
import type { TimeRange } from '@/data/timeline/clock';

export interface FeedState {
  feed: Feed | null;
  kind: FeedKind | null;
  status: FeedStatus;
  error: Error | null;
  world: StaticWorld | null;
  events: readonly CareEvent[];
  breathing: readonly BreathingSample[];
  range: TimeRange;
  /** Start using a feed: subscribe, load, mirror. Returns a detach function. */
  attach: (feed: Feed) => () => void;
}

const EMPTY = { start: 0, end: 0 };

function snapshot(feed: Feed) {
  return {
    status: feed.status,
    error: feed.error,
    world: feed.world,
    events: feed.events,
    breathing: feed.breathing,
    range: feed.timeRange,
  };
}

export const useFeedStore = create<FeedState>()((set, get) => ({
  feed: null,
  kind: null,
  status: 'idle',
  error: null,
  world: null,
  events: [],
  breathing: [],
  range: EMPTY,

  attach: (feed) => {
    set({ feed, kind: feed.kind, ...snapshot(feed) });
    const sync = () => {
      if (get().feed !== feed) return;
      const next = snapshot(feed);
      const prev = get();
      const rangeChanged =
        next.range.start !== prev.range.start || next.range.end !== prev.range.end;
      set({ ...next, range: rangeChanged ? next.range : prev.range });
    };
    const unsubscribe = feed.subscribe(sync);
    feed.load().catch(() => {
      // The failure is mirrored through status/error by `sync`.
    });
    return () => {
      unsubscribe();
      feed.dispose();
      if (get().feed === feed) {
        set({ feed: null, kind: null, status: 'idle', error: null, world: null, range: EMPTY });
      }
    };
  },
}));
