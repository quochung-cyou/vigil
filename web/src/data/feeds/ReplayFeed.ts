/** A Feed that replays a recorded scenario (a `Recording` JSON file). */
import type {
  BreathingSample,
  CareEvent,
  Recording,
  RecordingMeta,
  WorldFrame,
} from '@/data/contract';
import type { TimeRange } from '@/data/timeline/clock';
import { sampleFrames } from '@/data/timeline/sampleFrames';
import { Emitter } from './emitter';
import type { Feed, FeedListener, FeedStatus, StaticWorld } from './Feed';
import { loadRecording, parseRecording, type FetchLike, type LoadLabel } from './loadRecording';
import { useLoadProgress } from '@/data/load/loadProgress';
import { recordingCache, recordingKey } from './recordingCache';
import { RecordingError } from './recordingErrors';

export interface ReplayFeedOptions {
  /** URL of the recording, or a function that produces one (tests, file drops). */
  source: string | (() => Promise<Recording>);
  fetchImpl?: FetchLike;
  /**
   * For a URL source: the sha256 its JSON must have; any other file is
   * refused. A function resolves it when the feed loads (the site manifest's
   * entry, `siteFiles.requireListed`); if it throws, the feed fails with it.
   */
  expectedSha256?: string | (() => Promise<string>);
  /** For a URL source: report its download and parse in the stage loader. */
  progress?: LoadLabel;
}

const NO_EVENTS: readonly CareEvent[] = Object.freeze([]);
const NO_BREATHING: readonly BreathingSample[] = Object.freeze([]);
const NO_FRAMES: readonly WorldFrame[] = Object.freeze([]);
const EMPTY_RANGE: TimeRange = Object.freeze({ start: 0, end: 0 });

export function staticWorldOf(recording: Recording): StaticWorld {
  const { meta, layout, residents, robot, devices, sensors, lidarSpec, navMap, radarTraces } =
    recording;
  return {
    meta,
    layout,
    residents,
    robot,
    devices,
    sensors,
    lidarSpec: lidarSpec ?? null,
    navMap: navMap ?? null,
    radarTraces: radarTraces ?? [],
    // The room node's alarm episodes as it recorded them (data/home/episodes); none in older files.
    episodes: recording.episodes ?? [],
  };
}

export class ReplayFeed implements Feed {
  readonly kind = 'replay' as const;

  private readonly options: ReplayFeedOptions;
  private readonly emitter = new Emitter();
  private readonly abort = new AbortController();
  private recording: Recording | null = null;
  private staticWorld: StaticWorld | null = null;
  private range: TimeRange = EMPTY_RANGE;
  private currentStatus: FeedStatus = 'idle';
  private lastError: Error | null = null;
  private pending: Promise<void> | null = null;
  private cached: { t: number; frame: WorldFrame | null } | null = null;

  constructor(options: ReplayFeedOptions) {
    this.options = options;
  }

  get status(): FeedStatus {
    return this.currentStatus;
  }

  get error(): Error | null {
    return this.lastError;
  }

  get meta(): RecordingMeta | null {
    return this.recording?.meta ?? null;
  }

  get world(): StaticWorld | null {
    return this.staticWorld;
  }

  get events(): readonly CareEvent[] {
    return this.recording?.events ?? NO_EVENTS;
  }

  get breathing(): readonly BreathingSample[] {
    return this.recording?.breathing ?? NO_BREATHING;
  }

  get timeRange(): TimeRange {
    return this.range;
  }

  get frames(): readonly WorldFrame[] {
    return this.recording?.frames ?? NO_FRAMES;
  }

  /** Idempotent: concurrent and repeated calls share one load. */
  load(): Promise<void> {
    this.pending ??= this.run();
    return this.pending;
  }

  frameAt(t: number): WorldFrame | null {
    if (!this.recording) return null;
    if (this.cached?.t === t) return this.cached.frame;
    const frame = sampleFrames(this.recording.frames, t);
    this.cached = { t, frame };
    return frame;
  }

  subscribe(listener: FeedListener): () => void {
    return this.emitter.subscribe(listener);
  }

  dispose(): void {
    this.abort.abort();
    this.emitter.clear();
    this.currentStatus = 'closed';
  }

  private async run(): Promise<void> {
    this.setStatus('loading');
    try {
      const { source, expectedSha256, fetchImpl, progress } = this.options;
      const expected =
        typeof expectedSha256 === 'function' ? await expectedSha256() : expectedSha256;
      // The site's own fetch: one parsed copy per URL and sha256 for the session
      // (recordingCache), finished even if this feed is dropped meanwhile, so going back is
      // instant. A caller's own fetch (tests, file drops) loads as given.
      const key = typeof source === 'string' ? recordingKey(source, expected) : '';
      // Joining a link's prefetch still in flight: its progress (same key) is now this view's.
      if (progress && !fetchImpl && recordingCache.pending(key))
        useLoadProgress.getState().promote(progress.key);
      const recording =
        typeof source !== 'string'
          ? parseRecording(await source())
          : fetchImpl
            ? await loadRecording(source, fetchImpl, this.abort.signal, expected, progress)
            : await recordingCache.get(key, () =>
                loadRecording(source, undefined, undefined, expected, progress),
              );
      if (this.abort.signal.aborted) return;
      this.accept(recording);
    } catch (error) {
      if (this.abort.signal.aborted) return;
      this.lastError =
        error instanceof Error ? error : new RecordingError('invalid', String(error));
      this.setStatus('error');
      throw this.lastError;
    }
  }

  private accept(recording: Recording): void {
    const first = recording.frames[0];
    const last = recording.frames[recording.frames.length - 1];
    if (!first || !last)
      throw new RecordingError('invalid', 'Recording is not valid: it has no frames.');
    this.recording = recording;
    this.staticWorld = staticWorldOf(recording);
    this.range = { start: first.t, end: last.t };
    this.cached = null;
    this.lastError = null;
    this.setStatus('ready');
  }

  private setStatus(status: FeedStatus): void {
    this.currentStatus = status;
    this.emitter.emit();
  }
}
