/**
 * The 24-hour day (`public/recordings/day.json`) and its clock, in seconds
 * after midnight of the day. The Ward runs it on its own, fast (minutes per
 * real second); the resident view makes it follow the recording's playback
 * (`followClock`, useDayClockFollowsPlayback), so that page has one clock.
 */
import { create } from 'zustand';
import type { DayRecording } from '@/data/contract';
import { DAY_S } from './daySelectors';
import { parseDay } from './parseDay';

export type DayStatus = 'idle' | 'loading' | 'ready' | 'absent' | 'error';

/** Day-clock speeds, in day-seconds per real second. */
export const DAY_SPEEDS = [60, 600, 1800] as const;
export type DaySpeed = (typeof DAY_SPEEDS)[number];

export interface DayState {
  status: DayStatus;
  day: DayRecording | null;
  error: string | null;
  clockS: number;
  playing: boolean;
  speed: DaySpeed;
  load: (url: string) => Promise<void>;
  setClock: (clockS: number) => void;
  setPlaying: (playing: boolean) => void;
  setSpeed: (speed: DaySpeed) => void;
  /** Advance by a real-time step; wraps at midnight. */
  tick: (dtRealS: number) => void;
  /**
   * Show another clock's moment on the day (the resident view's playback:
   * one clock), as it is: the evening before stays below 0 and is never
   * wrapped onto the day's own evening. Stops the day's own clock.
   */
  followClock: (clockS: number) => void;
}

export const useDayStore = create<DayState>()((set, get) => ({
  status: 'idle',
  day: null,
  error: null,
  clockS: 2 * 3600 + 5 * 60,
  playing: false,
  speed: 600,
  load: async (url) => {
    if (get().status !== 'idle') return;
    set({ status: 'loading' });
    try {
      const response = await fetch(url);
      const type = response.headers.get('content-type') ?? '';
      if (response.status === 404 || type.includes('text/html')) {
        set({ status: 'absent' });
        return;
      }
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      set({ status: 'ready', day: parseDay(await response.json()) });
    } catch (error) {
      set({ status: 'error', error: error instanceof Error ? error.message : String(error) });
    }
  },
  setClock: (clockS) => set({ clockS: ((clockS % DAY_S) + DAY_S) % DAY_S }),
  setPlaying: (playing) => set({ playing }),
  setSpeed: (speed) => set({ speed }),
  tick: (dtRealS) => {
    const s = get();
    if (!s.playing) return;
    s.setClock(s.clockS + Math.min(dtRealS, 0.25) * s.speed);
  },
  followClock: (clockS) => set({ clockS, playing: false }),
}));
