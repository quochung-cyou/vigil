/**
 * A recording's ceiling-camera video clips (`renders/stream/<recording id>/stream.json`, format
 * `vigil-stream/2`), written by the radiometric optics simulator
 * (vigil-optics) from the same recording the twin plays. A clip is a window
 * of the recording the site may show (around each alarm episode the room
 * node recorded, an explicitly chosen window, or the whole recording) with
 * the channels it carries; every video is encoded at the lowest bitrate
 * that keeps the stated quality (`quality`, VMAF against the lossless
 * frames). Outside every clip there is no camera video: players ask
 * `clipAt` and say so when it answers null. Typed here (not in the
 * generated contract) and checked at load time.
 */

import { gridIndexAtOrBefore } from '@/data/timeline/ticks';

/** The camera channels a clip may carry (vigil-optics stream::manifest::CHANNELS). */
export const RENDER_CHANNELS = ['ir', 'depth', 'seg', 'privacy'] as const;
export type RenderChannel = (typeof RENDER_CHANNELS)[number];

export const STREAM_FORMAT = 'vigil-stream/2';

export interface StreamVideo {
  /** Relative to the manifest. */
  file: string;
  bytes: number;
  width: number;
  height: number;
  crf: number;
  /** Measured mean VMAF (`StreamManifest.quality.metric`). */
  vmaf: number;
}

export type ClipPurpose = 'episode' | 'explicit' | 'recording';

/** One recorded alarm episode, or one piece of a long one, a clip shows. */
export interface EpisodePiece {
  apartmentId: string;
  id: number;
  piece: number;
  pieces: number;
}

export interface StreamClip {
  id: string;
  purpose: ClipPurpose;
  /**
   * The recorded alarm episodes the clip shows: piece `piece` of `pieces`
   * (a long episode is published as two pieces with the gap between them
   * unpublished; vigil-optics stream/clips.rs).
   */
  episodes: EpisodePiece[];
  /** Recording time of the clip's first frame, seconds. */
  t0: number;
  durationS: number;
  frameCount: number;
  channels: Partial<Record<RenderChannel, StreamVideo>>;
}

export interface StreamManifest {
  generator: string;
  recording: string;
  /** Frames per second of every video (constant). */
  fps: number;
  /** The camera's rendered image size (each video states its own). */
  width: number;
  height: number;
  quality: { metric: string; threshold: number };
  clips: StreamClip[];
}

/**
 * One clip as a player uses it: playback time t maps to video time t − t0
 * inside [t0, t0 + durationS); `width`/`height` are its IR video's size
 * (else its first channel's).
 */
export interface StreamView {
  clipId: string;
  generator: string;
  recording: string;
  fps: number;
  t0: number;
  durationS: number;
  frameCount: number;
  width: number;
  height: number;
  channels: Partial<Record<RenderChannel, string>>;
  /** Total size of the clip's videos, bytes. */
  bytes: number;
}

type Json = Record<string, unknown>;
const isObj = (v: unknown): v is Json => typeof v === 'object' && v !== null && !Array.isArray(v);
const num = (v: unknown, what: string): number => {
  if (typeof v !== 'number' || !Number.isFinite(v))
    throw new Error(`stream.json: ${what} is not a number`);
  return v;
};
const positive = (v: unknown, what: string): number => {
  const n = num(v, what);
  if (n <= 0) throw new Error(`stream.json: ${what} must be positive`);
  return n;
};
const PURPOSES: readonly ClipPurpose[] = ['episode', 'explicit', 'recording'];

function parseVideo(v: unknown, what: string): StreamVideo {
  if (!isObj(v) || typeof v.file !== 'string' || !v.file)
    throw new Error(`stream.json: ${what} has no file`);
  const size = Array.isArray(v.size) ? v.size : [];
  return {
    file: v.file,
    bytes: num(v.bytes, `${what} bytes`),
    width: positive(size[0], `${what} width`),
    height: positive(size[1], `${what} height`),
    crf: num(v.crf, `${what} crf`),
    vmaf: num(v.vmaf, `${what} vmaf`),
  };
}

function parseClip(c: unknown, i: number): StreamClip {
  if (!isObj(c) || typeof c.id !== 'string') throw new Error(`stream.json: clip ${i} has no id`);
  const what = `clip ${c.id}`;
  if (!PURPOSES.includes(c.purpose as ClipPurpose))
    throw new Error(`stream.json: ${what} purpose ${String(c.purpose)}`);
  const channels: Partial<Record<RenderChannel, StreamVideo>> = {};
  const raw = isObj(c.channels) ? c.channels : {};
  for (const ch of RENDER_CHANNELS)
    if (raw[ch] !== undefined) channels[ch] = parseVideo(raw[ch], `${what} ${ch}`);
  if (Object.keys(channels).length === 0) throw new Error(`stream.json: ${what} has no videos`);
  const episodes = Array.isArray(c.episodes)
    ? c.episodes.filter(isObj).map((e) => ({
        apartmentId: String(e.apartmentId),
        id: num(e.id, `${what} episode id`),
        piece: positive(e.piece, `${what} episode piece`),
        pieces: positive(e.pieces, `${what} episode pieces`),
      }))
    : [];
  return {
    id: c.id,
    purpose: c.purpose as ClipPurpose,
    episodes,
    t0: num(c.t0, `${what} t0`),
    durationS: positive(c.durationS, `${what} durationS`),
    frameCount: positive(c.frameCount, `${what} frameCount`),
    channels,
  };
}

export function parseStream(data: unknown): StreamManifest {
  if (!isObj(data)) throw new Error('stream.json: not an object');
  if (data.format !== STREAM_FORMAT)
    throw new Error(`stream.json: format ${String(data.format)}, expected ${STREAM_FORMAT}`);
  if (!Array.isArray(data.clips) || data.clips.length === 0)
    throw new Error('stream.json: no clips');
  const q = isObj(data.quality) ? data.quality : {};
  return {
    generator: typeof data.generator === 'string' ? data.generator : '',
    recording: typeof data.recording === 'string' ? data.recording : '',
    fps: positive(data.fps, 'fps'),
    width: positive(data.width, 'width'),
    height: positive(data.height, 'height'),
    quality: {
      metric: typeof q.metric === 'string' ? q.metric : '',
      threshold: num(q.threshold, 'quality threshold'),
    },
    clips: data.clips.map(parseClip).sort((a, b) => a.t0 - b.t0),
  };
}

/** A clip as a player uses it. */
export function clipView(m: StreamManifest, clip: StreamClip): StreamView {
  const videos = Object.entries(clip.channels) as [RenderChannel, StreamVideo][];
  const sized = clip.channels.ir ?? videos[0]?.[1];
  if (!sized) throw new Error(`stream.json: clip ${clip.id} has no videos`);
  return {
    clipId: clip.id,
    generator: m.generator,
    recording: m.recording,
    fps: m.fps,
    t0: clip.t0,
    durationS: clip.durationS,
    frameCount: clip.frameCount,
    width: sized.width,
    height: sized.height,
    channels: Object.fromEntries(videos.map(([c, v]) => [c, v.file])),
    bytes: videos.reduce((s, [, v]) => s + v.bytes, 0),
  };
}

/** The clip covering recording time t (carrying `channel`, if given), or null: no camera video then. */
export function clipAt(m: StreamManifest, t: number, channel?: RenderChannel): StreamView | null {
  const c = m.clips.find(
    (c) =>
      t >= c.t0 &&
      t < c.t0 + c.durationS &&
      (channel === undefined || c.channels[channel] !== undefined),
  );
  return c ? clipView(m, c) : null;
}

/** A published window, and whether the gap after it splits one long episode. */
export interface ClipWindow {
  readonly clipId: string;
  readonly t0: number;
  readonly t1: number;
  /** The next window is the next piece of an episode this one shows (the time between is unpublished). */
  readonly gapAfter: boolean;
}

/** Every clip's window in time order, with the gaps inside long episodes marked. */
export function clipWindows(m: StreamManifest): ClipWindow[] {
  return m.clips.map((c, i) => {
    const next = m.clips[i + 1];
    const gapAfter =
      next !== undefined &&
      c.episodes.some(
        (e) =>
          e.piece < e.pieces &&
          next.episodes.some(
            (n) => n.apartmentId === e.apartmentId && n.id === e.id && n.piece === e.piece + 1,
          ),
      );
    return { clipId: c.id, t0: c.t0, t1: c.t0 + c.durationS, gapAfter };
  });
}

/** Recording time of the clip frame shown at playback time t (the frame captured at or before t). */
export function streamFrameTime(v: StreamView, t: number): number {
  const i = Math.min(v.frameCount - 1, Math.max(0, gridIndexAtOrBefore(t, v.t0, v.fps)));
  return v.t0 + i / v.fps;
}
