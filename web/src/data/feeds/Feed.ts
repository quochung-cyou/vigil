/**
 * A Feed is where the website gets the simulated world from: a recorded
 * scenario (ReplayFeed). No live 3D stream exists: in the product no poses or
 * images leave a site (live care data comes from data/api). Everything above
 * the data layer talks to this interface only.
 */
import type {
  BreathingSample,
  CareEvent,
  Recording,
  RecordingMeta,
  WorldFrame,
} from '@/data/contract';
import type { TimeRange } from '@/data/timeline/clock';

/** The parts of a recording that do not change from frame to frame. */
export type StaticWorld = Pick<
  Recording,
  | 'meta'
  | 'layout'
  | 'residents'
  | 'robot'
  | 'devices'
  | 'sensors'
  | 'lidarSpec'
  | 'navMap'
  | 'radarTraces'
  | 'episodes'
>;

export type FeedKind = 'replay';

export type FeedStatus =
  'idle' | 'loading' | 'connecting' | 'ready' | 'reconnecting' | 'error' | 'closed';

export type FeedListener = () => void;

export interface Feed {
  readonly kind: FeedKind;
  readonly status: FeedStatus;
  /** Last error, if `status` is "error" (or a reconnect was caused by one). */
  readonly error: Error | null;
  readonly meta: RecordingMeta | null;
  readonly world: StaticWorld | null;
  /**
   * Care events and breathing samples in ascending time. These arrays are
   * replaced, never mutated, when they change, so they can be compared by
   * reference (React state, memo keys).
   */
  readonly events: readonly CareEvent[];
  readonly breathing: readonly BreathingSample[];
  /** Times for which frames are available. */
  readonly timeRange: TimeRange;
  /**
   * Every frame currently held, ascending (replay: the whole recording; live:
   * the sliding window). Use `timeRange` as the change key when memoising.
   */
  readonly frames: readonly WorldFrame[];

  /** Fetch the recording, or connect to the gateway. Resolves when the feed is ready. */
  load(): Promise<void>;
  /** The world at time t (interpolated), or null before any frame is known. */
  frameAt(t: number): WorldFrame | null;
  /** Called after any change to status, world, events, breathing or frames. */
  subscribe(listener: FeedListener): () => void;
  /** Stop timers and sockets; the feed is unusable afterwards. */
  dispose(): void;
}
