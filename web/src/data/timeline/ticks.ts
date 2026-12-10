/**
 * One simulator tick, read from two clocks (the web's port of vigil-core's
 * `tick` module: the same rule, the same numbers).
 *
 * The World stamps its records with its f32 tick time, `i as f32 * 0.01`.
 * A stream's frame grid is the exact decimal `t0 + i / fps`. So a tick can
 * read a hair under or over its grid frame. Tick 16910 reads 169.09999 in a
 * file, against the grid's 169.1. A time within `crossClockSlackS` of a grid
 * frame is that frame's tick.
 */

const word = new DataView(new ArrayBuffer(4));

/** The float32 spacing at t s: the gap from |t| as a float32 to the next one up. */
function f32SpacingS(t: number): number {
  word.setFloat32(0, Math.abs(t));
  const x = word.getFloat32(0);
  word.setUint32(0, word.getUint32(0) + 1);
  return word.getFloat32(0) - x;
}

/**
 * How far apart two records of one tick can read, s: half a millisecond plus
 * two float32 spacings at t. That is 0.74 ms on an 18 min night and 16 ms at
 * 104 400 s, far under half a 10 fps frame. It matches
 * vigil_core::tick::cross_clock_slack_s. From 65 536 s (18.2 h) it is wider
 * than one 10 ms tick, so there it names a frame of a grid up to 31 fps, not
 * necessarily a tick.
 */
export function crossClockSlackS(t: number): number {
  return 0.5e-3 + 2 * f32SpacingS(t);
}

/**
 * Index of the grid frame (t0 + i / fps) captured at or before t, where t may
 * be a recorded tick: a tick a hair under its grid frame is that frame.
 * Unclamped: the caller clamps to its clip.
 */
export function gridIndexAtOrBefore(t: number, t0: number, fps: number): number {
  return Math.floor((t + crossClockSlackS(t) - t0) * fps);
}
