import { useEffect } from 'react';
import { usePlaybackStore } from '@/data/store/playbackStore';

/**
 * Drives the playback clock from requestAnimationFrame for every page:
 * the recording advances by real time × speed. (Live care data comes from
 * Vigil Cloud's change feed, data/api, not from the playback clock.)
 */
export function usePlaybackLoop(): void {
  useEffect(() => {
    let frame = 0;
    let last = performance.now();
    const loop = (now: number) => {
      const dt = (now - last) / 1000;
      last = now;
      usePlaybackStore.getState().tick(dt);
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(frame);
  }, []);
}
