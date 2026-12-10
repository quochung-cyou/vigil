/**
 * Which perception frame belongs to what is on screen. The camera analyses
 * frames at its own rate (5 Hz); the stream shows the same camera at 10 fps.
 * The perception drawn over a video frame is the latest analysed frame
 * captured at or before that video frame: never one from the future.
 * Allocation-free (binary search), for use every animation frame.
 */
import { indexAtOrBefore, type Timed } from '@/data/timeline/frameIndex';
import { crossClockSlackS } from '@/data/timeline/ticks';

/** Recording time of the video frame on screen at the element's `currentTime` (seconds). */
export function videoFrameTime(currentTime: number, t0: number, fps: number): number {
  return t0 + Math.floor(currentTime * fps + 1e-6) / fps;
}

/**
 * Index of the latest frame at or before recording time `t`, or −1 before the
 * first. Frame times are the World's float32 ticks and `t` is often a video
 * grid's decimal, so a frame within the cross-clock slack of `t` counts as at
 * `t` (ticks.ts). The slack is never near the 0.2 s between frames.
 */
export function frameIndexAtOrBefore(frames: readonly Timed[], t: number): number {
  return indexAtOrBefore(frames, t + crossClockSlackS(t));
}

/** The perception frame index for a video element's `currentTime`. */
export function frameIndexForVideo(
  frames: readonly Timed[],
  currentTime: number,
  t0: number,
  fps: number,
): number {
  return frameIndexAtOrBefore(frames, videoFrameTime(currentTime, t0, fps));
}
