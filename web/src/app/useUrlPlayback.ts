import { useEffect, useMemo } from 'react';
import { useLocation } from 'react-router';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { activeTimeline, useTimelineStore } from '@/data/store/timelineStore';
import { useViewStore } from '@/data/store/viewStore';
import { parseUrlPlayback } from './urlPlayback';

/**
 * Apply `?t=…&paused=1&view=…` from the URL: on load and whenever the query
 * changes (e.g. a "Watch" chip linking to `#/twin/wing_night_apt-1?t=0`). Time
 * settings wait until the active timeline knows its range, and apply again
 * when a page claims another timeline (the care-home wing's night is a
 * timeline of its own, so `?t=765` must be applied to the wing's range).
 */
export function useUrlPlayback(): void {
  const { search } = useLocation();
  const url = useMemo(() => parseUrlPlayback(new URLSearchParams(search)), [search]);
  const ready = useTimelineStore((s) => {
    const active = activeTimeline(s);
    return active.range.end > active.range.start ? active.id : null;
  });

  useEffect(() => {
    const view = useViewStore.getState();
    if (url.view) view.setPreset(url.view);
    for (const layer of url.hide) view.setLayer(layer, false);
    if (url.still) view.setStill(true);
    if (url.quality) view.setQuality(url.quality);
  }, [url]);

  useEffect(() => {
    if (!ready) return;
    const playback = usePlaybackStore.getState();
    if (url.speed) playback.setSpeed(url.speed);
    if (url.t !== null) playback.seek(url.t);
    if (url.paused) playback.pause();
  }, [ready, url]);
}
