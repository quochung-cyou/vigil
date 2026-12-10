import { useEffect } from 'react';
import { usePlaybackStore } from './playbackStore';
import { useTimelineStore, type TimelineSource } from './timelineStore';

/**
 * Make `source` the playback timeline while the calling page is mounted
 * (null: nothing to claim yet). The playback time is kept, clamped into the
 * claimed range, so a deep link (`?t=…`) applied before or after the claim
 * holds; when the page goes away, playback returns to where it was.
 */
export function useTimelineClaim(source: TimelineSource | null): void {
  useEffect(() => {
    if (!source) return;
    const before = usePlaybackStore.getState().t;
    const release = useTimelineStore.getState().claim(source);
    return () => {
      release();
      usePlaybackStore.getState().seek(before);
    };
  }, [source]);
}
