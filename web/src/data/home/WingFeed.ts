/**
 * The care-home wing recording as a feed: loaded once, then sampled at any
 * playback time (cached per time, so every reader in a frame shares one
 * interpolation).
 */
import type { WingFrame, WingRecording } from '@/data/contract';
import { loadJsonRecording, type FetchLike } from '@/data/feeds/loadRecording';
import type { TimeRange } from '@/data/timeline/clock';
import { parseWing } from './parseWing';
import { sampleWingFrame } from './wingFrames';

export type WingStatus = 'idle' | 'loading' | 'ready' | 'error';

export class WingFeed {
  private loading: Promise<WingRecording> | null = null;
  private cached: { t: number; frame: WingFrame | null } | null = null;
  status: WingStatus = 'idle';
  error: Error | null = null;
  recording: WingRecording | null = null;

  constructor(
    private readonly url: string,
    private readonly fetchImpl?: FetchLike,
  ) {}

  /** Fetch and validate (once; later calls share the same promise). */
  load(): Promise<WingRecording> {
    if (!this.loading) {
      this.status = 'loading';
      this.loading = loadJsonRecording(this.url, parseWing, this.fetchImpl, undefined, undefined, {
        key: 'care-home-night',
        label: 'The care home night',
      }).then(
        (recording) => {
          this.recording = recording;
          this.status = 'ready';
          return recording;
        },
        (error: unknown) => {
          this.error = error instanceof Error ? error : new Error(String(error));
          this.status = 'error';
          this.loading = null;
          throw this.error;
        },
      );
    }
    return this.loading;
  }

  get timeRange(): TimeRange {
    const frames = this.recording?.frames ?? [];
    const first = frames[0];
    const last = frames[frames.length - 1];
    return first && last ? { start: first.t, end: last.t } : { start: 0, end: 0 };
  }

  /** The wing at time t (interpolated), or null before the recording is loaded. */
  frameAt(t: number): WingFrame | null {
    if (!this.recording) return null;
    if (this.cached?.t === t) return this.cached.frame;
    const frame = sampleWingFrame(this.recording.frames, t);
    this.cached = { t, frame };
    return frame;
  }
}
