/**
 * When a sensor video follows the playing clock, and how far it may drift
 * from it before a re-seek: videoSync's follow mode (see videoSync.ts).
 *
 * No imports, so the site's tools read the same rule under node
 * (tools/camera_check.mjs checks the drift at every speed that follows).
 */

/** Playback rates a browser plays smoothly. */
export const MIN_RATE = 0.25;
export const MAX_RATE = 16;
/** Smallest drift corrected while following, seconds of video. */
export const MIN_DRIFT_S = 0.25;
/** Display refresh assumed for the drift allowance at high speed, Hz. */
const DISPLAY_HZ = 60;

export const clampRate = (speed: number) => Math.min(MAX_RATE, Math.max(MIN_RATE, speed));

/** Whether a clock playing at `speed` is followed by the video (faster ones hold frames). */
export const follows = (speed: number) => speed <= MAX_RATE;

/**
 * Drift allowed while following before re-seeking: at least MIN_DRIFT_S and
 * one stream frame, and two display refreshes' worth of video at high speed
 * (at 16× the clock moves ~0.27 s of video between two screen frames).
 */
export function driftTolerance(speed: number, fps: number): number {
  return Math.max(MIN_DRIFT_S, 1 / fps, (2 * clampRate(speed)) / DISPLAY_HZ);
}
