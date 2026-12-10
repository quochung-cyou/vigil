/**
 * One clock on the resident view: while mounted, the day clock is the
 * recording's playback time on the day (`startClockS + t`), and a pick on the
 * day's ring seeks the playback, never a second clock.
 */
import { useCallback, useEffect } from 'react';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { useDayStore } from './dayStore';

/** The day clock of playback time `t` for a recording whose t = 0 is `startClockS` on the day. */
export function dayClockOf(startClockS: number, t: number): number {
  return startClockS + t;
}

/** Playback time of day clock `clockS` (the inverse of dayClockOf). */
export function playbackTimeOf(startClockS: number, clockS: number): number {
  return clockS - startClockS;
}

/** Keeps the day clock on the playback time; returns the seek for a pick on the day's ring. */
export function useDayClockFollowsPlayback(startClockS: number | null): (clockS: number) => void {
  useEffect(() => {
    if (startClockS === null) return;
    const follow = (t: number) => useDayStore.getState().followClock(dayClockOf(startClockS, t));
    follow(usePlaybackStore.getState().t);
    return usePlaybackStore.subscribe((s, prev) => {
      if (s.t !== prev.t) follow(s.t);
    });
  }, [startClockS]);
  return useCallback(
    (clockS: number) => {
      if (startClockS !== null)
        usePlaybackStore.getState().seek(playbackTimeOf(startClockS, clockS));
    },
    [startClockS],
  );
}
