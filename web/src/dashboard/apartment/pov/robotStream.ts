/**
 * The robot's camera streams for the recording being played
 * (`recordings/<recording id>_robot.json`, `vigil-robot-stream/1`, written
 * by vigil_robot_stream; docs/ROBOT_SENSORS.md §4).
 *
 * Shown only when they provably belong to what is on screen: the manifest
 * names this recording, and for replays its `recordingSha256` is the run's
 * full JSON behind the site's copy of it (`recordings/manifest.json`,
 * data/feeds/siteFiles). A missing manifest is a normal state ("absent":
 * the robot's streams were not rendered for this recording); anything else
 * wrong is an error with the reason.
 */
import { create } from 'zustand';
import type { RobotStreamManifest, RobotVideo } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { requireMadeFrom } from '@/data/feeds/siteFiles';
import { crossClockSlackS } from '@/data/timeline/ticks';

export const ROBOT_STREAM_FORMAT = 'vigil-robot-stream/1';

export type RobotView = 'head' | 'silhouette' | 'depth';

export function robotStreamPath(recordingId: string): string {
  return `recordings/${recordingId}_robot.json`;
}

/** Directory the manifest's files are relative to. */
export const ROBOT_STREAM_DIR = 'recordings/';

function fail(why: string): never {
  throw new Error(`robot stream: ${why}`);
}

function video(v: unknown, name: string): RobotVideo | null {
  if (v === null || v === undefined) return null;
  if (typeof v !== 'object') fail(`${name} is not an object`);
  const o = v as Record<string, unknown>;
  const file = o.file;
  if (typeof file !== 'string' || file.includes('/') || file.includes('..'))
    fail(`${name}.file must be a file name`);
  const frameT = o.frameT;
  if (!Array.isArray(frameT) || !frameT.every((t) => typeof t === 'number'))
    fail(`${name}.frameT is not a list of times`);
  for (let i = 1; i < frameT.length; i++)
    if ((frameT[i] as number) < (frameT[i - 1] as number))
      fail(`${name}.frameT is not in time order at ${i}`);
  const num = (k: string) => {
    const x = o[k];
    if (typeof x !== 'number' || !(x > 0)) fail(`${name}.${k} must be a positive number`);
    return x;
  };
  return {
    file,
    sha256: typeof o.sha256 === 'string' ? o.sha256 : fail(`${name}.sha256 missing`),
    width: num('width'),
    height: num('height'),
    fps: num('fps'),
    frameT,
    description: typeof o.description === 'string' ? o.description : '',
  };
}

export function parseRobotStream(data: unknown): RobotStreamManifest {
  if (typeof data !== 'object' || data === null) fail('not an object');
  const o = data as Record<string, unknown>;
  if (o.format !== ROBOT_STREAM_FORMAT)
    fail(`format ${String(o.format)}, expected ${ROBOT_STREAM_FORMAT}`);
  if (typeof o.recording !== 'string' || typeof o.recordingSha256 !== 'string')
    fail('recording and recordingSha256 are required');
  const range = o.depthRangeM;
  if (!Array.isArray(range) || range.length !== 2) fail('depthRangeM must be [near, far]');
  return {
    format: ROBOT_STREAM_FORMAT,
    recording: o.recording,
    recordingSha256: o.recordingSha256,
    depthPeriodS:
      typeof o.depthPeriodS === 'number' ? o.depthPeriodS : fail('depthPeriodS missing'),
    depthRangeM: [Number(range[0]), Number(range[1])],
    depth: video(o.depth, 'depth'),
    silhouette: video(o.silhouette, 'silhouette'),
    head: video(o.head, 'head'),
    cloud: typeof o.cloud === 'string' ? o.cloud : null,
    notes: Array.isArray(o.notes) ? o.notes.filter((n): n is string => typeof n === 'string') : [],
  };
}

/**
 * Video frame for recording time `t`: the last frame at or before `t` if it
 * is at most `maxGapS` old, else null (the sensor was off, or the shutter
 * closed). Same rule as vigil-contract `RobotVideo::frame_at`.
 */
export function frameAt(v: RobotVideo, t: number, maxGapS: number): number | null {
  const ts = v.frameT;
  let lo = 0;
  let hi = ts.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    // frameT holds the World's float32 ticks: one within the cross-clock slack of t is at t (ticks.ts).
    if ((ts[mid] ?? Infinity) <= t + crossClockSlackS(t)) lo = mid + 1;
    else hi = mid;
  }
  const last = ts[lo - 1];
  return last !== undefined && t - last <= maxGapS ? lo - 1 : null;
}

/** Video time that shows frame `i` (its middle, so a seek lands on it). */
export function videoTimeOf(v: RobotVideo, i: number): number {
  return (i + 0.5) / v.fps;
}

/** How long one frame stays valid: one and a half of the video's frame periods. */
export function maxGapS(v: RobotVideo): number {
  return 1.5 / v.fps;
}

export type RobotStreamStatus = 'idle' | 'loading' | 'ready' | 'absent' | 'error';

interface RobotStreamState {
  recordingId: string | null;
  status: RobotStreamStatus;
  manifest: RobotStreamManifest | null;
  error: string | null;
  /** `replay`: check the stream against the site's recording (a live feed has no file). */
  load: (recordingId: string, replay: boolean) => void;
}

export const useRobotStreamStore = create<RobotStreamState>()((set, get) => ({
  recordingId: null,
  status: 'idle',
  manifest: null,
  error: null,
  load: (recordingId, replay) => {
    if (get().recordingId === recordingId) return;
    set({ recordingId, status: 'loading', manifest: null, error: null });
    const done = (s: Partial<RobotStreamState>) => {
      if (get().recordingId === recordingId) set(s);
    };
    void (async () => {
      try {
        const res = await fetch(assetUrl(robotStreamPath(recordingId)));
        const html = (res.headers.get('content-type') ?? '').includes('text/html');
        if (res.status === 404 || html) return done({ status: 'absent' });
        if (!res.ok) throw new Error(`robot stream: HTTP ${res.status}`);
        const m = parseRobotStream(await res.json());
        if (m.recording !== recordingId)
          throw new Error(`robot stream is for recording "${m.recording}", not "${recordingId}"`);
        if (replay) await requireMadeFrom(recordingId, m.recordingSha256, 'the robot stream');
        done({ status: 'ready', manifest: m });
      } catch (e) {
        done({ status: 'error', error: e instanceof Error ? e.message : String(e) });
      }
    })();
  },
}));
