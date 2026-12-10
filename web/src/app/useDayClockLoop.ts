import { useEffect } from 'react';
import { useDayStore } from '@/data/day/dayStore';

/** Drives the 24-hour day clock from requestAnimationFrame (independent of episode playback). */
export function useDayClockLoop(): void {
  useEffect(() => {
    let frame = 0;
    let last = performance.now();
    const loop = (now: number) => {
      useDayStore.getState().tick((now - last) / 1000);
      last = now;
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(frame);
  }, []);
}
