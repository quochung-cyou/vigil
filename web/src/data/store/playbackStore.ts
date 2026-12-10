/**
 * Playback state shared by every page: the current recording time, play /
 * pause, speed and loop. The render loop calls `tick`; the scene reads `t`
 * imperatively each frame, the UI subscribes with narrow selectors.
 */
import { create } from 'zustand';
import {
  advanceClock,
  clampToRange,
  nextLag,
  NOT_LAGGING,
  startPlayback,
  stepCapped,
  type PlaybackSpeed,
  type TimeRange,
} from '@/data/timeline/clock';

export interface PlaybackState {
  t: number;
  playing: boolean;
  speed: PlaybackSpeed;
  loop: boolean;
  range: TimeRange;
  /** The clock is behind real time: the page draws under 4 frames/s (clock.ts nextLag). */
  lagging: boolean;
  /** nextLag's run count (internal). */
  lagRun: number;

  play: () => void;
  pause: () => void;
  toggle: () => void;
  seek: (t: number) => void;
  seekBy: (dt: number) => void;
  setSpeed: (speed: PlaybackSpeed) => void;
  setLoop: (loop: boolean) => void;
  /** Adopt a feed's time range, keeping `t` inside it. */
  setRange: (range: TimeRange) => void;
  /** Advance by a real-time step (seconds). */
  tick: (dtRealS: number) => void;
}

export const usePlaybackStore = create<PlaybackState>()((set, get) => ({
  t: 0,
  playing: true,
  speed: 4,
  loop: true,
  range: { start: 0, end: 0 },
  lagging: NOT_LAGGING.lagging,
  lagRun: NOT_LAGGING.run,

  play: () =>
    set((s) => {
      const next = startPlayback(s, s.range);
      return {
        t: next.t,
        playing: next.playing,
        lagging: NOT_LAGGING.lagging,
        lagRun: NOT_LAGGING.run,
      };
    }),
  pause: () => set({ playing: false }),
  toggle: () => (get().playing ? get().pause() : get().play()),
  seek: (t) => set((s) => ({ t: clampToRange(t, s.range) })),
  seekBy: (dt) => get().seek(get().t + dt),
  setSpeed: (speed) => set({ speed }),
  setLoop: (loop) => set({ loop }),
  setRange: (range) => set((s) => ({ range, t: clampToRange(s.t, range) })),
  tick: (dtRealS) => {
    const s = get();
    if (!s.playing) return;
    const next = advanceClock(s, s.range, dtRealS);
    const lag = nextLag({ lagging: s.lagging, run: s.lagRun }, stepCapped(s, dtRealS));
    if (
      next.t !== s.t ||
      next.playing !== s.playing ||
      lag.lagging !== s.lagging ||
      lag.run !== s.lagRun
    ) {
      set({ t: next.t, playing: next.playing, lagging: lag.lagging, lagRun: lag.run });
    }
  },
}));

/** Current time without subscribing (render loops, event handlers). */
export function currentTime(): number {
  return usePlaybackStore.getState().t;
}
