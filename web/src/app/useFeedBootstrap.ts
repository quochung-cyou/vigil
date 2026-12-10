import { useEffect } from 'react';
import { feedConfig } from '@/data/config';
import { createFeed } from '@/data/feeds/createFeed';
import { useFeedStore, type FeedState } from '@/data/store/feedStore';
import { usePlaybackStore } from '@/data/store/playbackStore';
import {
  activeTimeline,
  FEED_TIMELINE_ID,
  useTimelineStore,
  type TimelineSource,
} from '@/data/store/timelineStore';

function feedTimeline(s: FeedState): TimelineSource {
  return {
    id: FEED_TIMELINE_ID,
    range: s.range,
    startClockS: s.world?.meta.startClockS ?? null,
    events: s.events,
    recordingId: s.world?.meta.id ?? null,
  };
}

/**
 * Create the configured feed once and attach it to the store. The feed is
 * the default timeline; the playback clock follows whichever timeline is
 * active (a page may claim its own, e.g. the care-home wing).
 */
export function useFeedBootstrap(): void {
  useEffect(() => {
    const detach = useFeedStore.getState().attach(createFeed(feedConfig));
    const timeline = useTimelineStore.getState();
    timeline.setBase(feedTimeline(useFeedStore.getState()));
    const unsubscribeFeed = useFeedStore.subscribe((state, prev) => {
      if (
        state.range !== prev.range ||
        state.events !== prev.events ||
        state.world !== prev.world
      ) {
        useTimelineStore.getState().setBase(feedTimeline(state));
      }
    });
    usePlaybackStore.getState().setRange(activeTimeline(useTimelineStore.getState()).range);
    const unsubscribeTimeline = useTimelineStore.subscribe((state, prev) => {
      const next = activeTimeline(state).range;
      if (next !== activeTimeline(prev).range) usePlaybackStore.getState().setRange(next);
    });
    return () => {
      unsubscribeTimeline();
      unsubscribeFeed();
      detach();
    };
  }, []);
}
