/**
 * The Mapping view's own playback clock: seconds into the mapping run,
 * advanced every frame while playing (times `speed`), clamped to `end`.
 * A plain object outside React state, so playback never re-renders; the
 * scene reads `current` inside useFrame.
 */
export class PlaybackClock {
  current = 0;
  playing = true;
  speed = 8;
  private shown = -1;

  constructor(public end: number) {}

  /** Advance by a frame of `dt` seconds; true when the whole second shown changed. */
  step(dt: number): boolean {
    if (this.playing)
      this.current = Math.min(this.end, this.current + Math.min(dt, 0.1) * this.speed);
    const s = Math.round(this.current);
    if (s === this.shown) return false;
    this.shown = s;
    return true;
  }

  seek(t: number) {
    this.current = Math.max(0, Math.min(this.end, t));
  }

  setSpeed(s: number) {
    this.speed = s;
  }

  /** Play or pause; playing again from the end restarts. */
  toggle(): boolean {
    if (!this.playing && this.current >= this.end) this.current = 0;
    this.playing = !this.playing;
    return this.playing;
  }
}

/** "m:ss" for seconds. */
export function clockText(t: number): string {
  const s = Math.max(0, Math.round(t));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}
