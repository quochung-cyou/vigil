/**
 * Keeping a sensor video on the playback clock: what to do with a <video>
 * on each tick. Pure (SyncedVideo applies it), so the policy is tested.
 *
 * Two modes:
 *  - follow: the clock is playing at a rate a video can play (≤ 16×) inside
 *    the stream. The video plays at the clock's speed and is re-seeked only
 *    when it drifts beyond a tolerance (seeking every tick would stutter).
 *  - hold: paused, scrubbing, faster than a video can play, outside the
 *    stream, or the clock lagging (the page draws under 4 frames/s, so the
 *    clock runs slower than the video would). The video is paused on the
 *    frame captured at or before t;
 *    seeks are throttled and never stacked, and the previous frame stays
 *    on screen until the new one is decoded (what a <video> does anyway).
 */

import { gridIndexAtOrBefore } from '@/data/timeline/ticks';
import { clampRate, driftTolerance, follows } from './followMode';

// The follow-mode rule and its tolerance live in followMode.ts (no imports,
// so the site's tools read them too).
export { MIN_RATE, MAX_RATE, MIN_DRIFT_S, clampRate, driftTolerance, follows } from './followMode';

/** Minimum gap between seeks while holding (scrubbing), ms. */
export const SEEK_THROTTLE_MS = 120;

export interface ClockState {
  t: number;
  playing: boolean;
  speed: number;
  /**
   * The clock is behind real time: the page draws under 4 frames/s (clock.ts nextLag). A followed
   * video would run ahead of the scene and jump back at each re-seek, so the panel holds the
   * clock's frame instead.
   */
  lagging?: boolean;
}

export interface VideoState {
  /** currentTime, seconds. */
  time: number;
  paused: boolean;
  seeking: boolean;
}

export interface StreamTiming {
  t0: number;
  durationS: number;
  fps: number;
}

export interface SyncAction {
  mode: 'follow' | 'hold';
  play: boolean;
  pause: boolean;
  /** playbackRate to set (follow), or null to leave it. */
  rate: number | null;
  /** currentTime to set, or null. */
  seekTo: number | null;
}

/**
 * Video time of the frame captured at or before t (its middle, so the seek
 * lands on it). t may be a recorded tick (a clicked event), which reads a hair
 * under its grid frame (ticks.ts).
 */
export function holdTarget(t: number, s: StreamTiming): number {
  const frames = Math.round(s.durationS * s.fps);
  const i = Math.min(frames - 1, Math.max(0, gridIndexAtOrBefore(t, s.t0, s.fps)));
  return (i + 0.5) / s.fps;
}

/** Continuous video time for t while following. */
export function followTarget(t: number, s: StreamTiming): number {
  return Math.min(s.durationS - 0.5 / s.fps, Math.max(0, t - s.t0));
}

export function syncStep(
  clock: ClockState,
  video: VideoState,
  s: StreamTiming,
  nowMs: number,
  lastSeekMs: number,
): SyncAction {
  const inside = clock.t >= s.t0 && clock.t < s.t0 + s.durationS - 0.5 / s.fps;
  if (clock.playing && follows(clock.speed) && inside && !clock.lagging) {
    const target = followTarget(clock.t, s);
    const drift = Math.abs(video.time - target);
    const seekTo = !video.seeking && drift > driftTolerance(clock.speed, s.fps) ? target : null;
    return {
      mode: 'follow',
      play: video.paused,
      pause: false,
      rate: clampRate(clock.speed),
      seekTo,
    };
  }
  const target = holdTarget(clock.t, s);
  const off = Math.abs(video.time - target) > 0.5 / s.fps;
  const throttled = nowMs - lastSeekMs < SEEK_THROTTLE_MS;
  return {
    mode: 'hold',
    play: false,
    pause: !video.paused,
    rate: null,
    seekTo: off && !video.seeking && !throttled ? target : null,
  };
}
