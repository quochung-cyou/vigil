/**
 * The playback clock as a pure state transition, so the store, the render
 * loop and the tests all share one definition of "advance by dt".
 */

export const PLAYBACK_SPEEDS = [1, 4, 16, 64] as const;
export type PlaybackSpeed = (typeof PLAYBACK_SPEEDS)[number];

export interface TimeRange {
  readonly start: number;
  readonly end: number;
}

export interface ClockState {
  readonly t: number;
  readonly playing: boolean;
  readonly speed: number;
  readonly loop: boolean;
}

/** Real-time steps longer than this (tab in background, debugger) are capped. */
export const MAX_REAL_STEP_S = 0.25;

/**
 * Whether this step of a playing clock was capped. If so, the clock fell behind real time on it.
 * A page drawing below 1 / MAX_REAL_STEP_S = 4 frames/s caps every step: its clock runs at
 * (frame rate × MAX_REAL_STEP_S) of real time, while a <video> keeps real time.
 */
export function stepCapped(state: ClockState, dtRealS: number): boolean {
  return state.playing && dtRealS > MAX_REAL_STEP_S;
}

/**
 * [D] Time to engage the lagging state when the page draws just under 4 frames/s: about half a second.
 */
export const LAG_ENGAGE_S = 0.5;

/**
 * Capped steps in a row before the clock counts as lagging. At least 2, so that one long frame
 * (a GC pause, a tab coming back) never trips it. At most LAG_ENGAGE_S / MAX_REAL_STEP_S, so that
 * it engages within LAG_ENGAGE_S at the 4 frames/s threshold, where each step is just over
 * MAX_REAL_STEP_S. Both give 2.
 */
export const LAG_ON_TICKS = Math.max(2, Math.ceil(LAG_ENGAGE_S / MAX_REAL_STEP_S));

/**
 * [D] Uncapped steps in a row before lagging clears: 2. Symmetric with LAG_ON_TICKS, so that one fast
 * frame inside a slow run does not flap the panel between hold and follow.
 */
export const LAG_OFF_TICKS = 2;

export interface LagState {
  /** The clock is behind real time (videoSync then holds the clock's frame instead of following). */
  readonly lagging: boolean;
  /** Steps in a row of the kind that would flip `lagging`. */
  readonly run: number;
}

export const NOT_LAGGING: LagState = { lagging: false, run: 0 };

/** The lagging state after one step (hysteresis: LAG_ON_TICKS capped on, LAG_OFF_TICKS uncapped off). */
export function nextLag(prev: LagState, capped: boolean): LagState {
  if (!prev.lagging) {
    const run = capped ? prev.run + 1 : 0;
    return run >= LAG_ON_TICKS ? { lagging: true, run: 0 } : { lagging: false, run };
  }
  const run = capped ? 0 : prev.run + 1;
  return run >= LAG_OFF_TICKS ? NOT_LAGGING : { lagging: true, run };
}

export function clampToRange(t: number, range: TimeRange): number {
  if (!Number.isFinite(t)) return range.start;
  return Math.min(range.end, Math.max(range.start, t));
}

/**
 * Advance the clock by a real-time step `dtRealS`. Playback time moves by
 * `dtRealS × speed`. At the end it wraps to the start when looping, otherwise
 * it stops on the last instant.
 */
export function advanceClock(state: ClockState, range: TimeRange, dtRealS: number): ClockState {
  if (!state.playing) return state;
  const span = range.end - range.start;
  if (span <= 0) return { ...state, t: range.start, playing: false };
  const step = Math.min(Math.max(dtRealS, 0), MAX_REAL_STEP_S) * state.speed;
  const next = state.t + step;
  if (next <= range.end) return { ...state, t: Math.max(range.start, next) };
  if (state.loop) {
    return { ...state, t: range.start + ((next - range.start) % span) };
  }
  return { ...state, t: range.end, playing: false };
}

/** Starting playback at the very end rewinds first, like a media player. */
export function startPlayback(state: ClockState, range: TimeRange): ClockState {
  const atEnd = state.t >= range.end - 1e-6;
  return { ...state, playing: true, t: atEnd ? range.start : state.t };
}
