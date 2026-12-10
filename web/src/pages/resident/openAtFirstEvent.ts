/**
 * The Resident page opens a few seconds before the resident's first alert
 * or alarm (visual audit, Resident), not at an uneventful t = 0. A time
 * already chosen (a deep link, or playback moved on another page) is kept.
 */
import { useEffect } from 'react';
import type { CareEvent } from '@/data/contract';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackStore } from '@/data/store/playbackStore';

/** Seconds shown before the first event [D]: enough to see what led to it. */
export const LEAD_S = 10;

/** Where to open: just before the resident's first non-Info event, or null when there is none. */
export function openingTime(
  events: readonly CareEvent[],
  residentId: string,
  rangeStart: number,
  leadS = LEAD_S,
): number | null {
  const first = events.find((e) => e.residentId === residentId && e.severity !== 'Info');
  return first ? Math.max(rangeStart, first.t - leadS) : null;
}

export function useOpenAtFirstEvent(residentId: string | null): void {
  const events = useFeedStore((s) => s.events);
  const start = useFeedStore((s) => s.range.start);
  useEffect(() => {
    if (!residentId) return;
    const t = openingTime(events, residentId, start);
    if (t === null) return;
    const playback = usePlaybackStore.getState();
    // Only from the very start: never override a time the user or a link chose.
    if (playback.t > start + 0.5) return;
    playback.seek(t);
  }, [residentId, events, start]);
}
