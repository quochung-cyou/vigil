/**
 * Pure helpers for tools/camera_check.mjs: the Twin's camera panel must show
 * the camera frame of the moment being played, from the apartment's own
 * episode clips (renders/stream/<recording id>/stream.json, vigil-stream/2).
 * Tested in cameraCheck.test.mjs.
 */

import { driftTolerance, follows } from '../../src/dashboard/apartment/pov/followMode.ts';
import { PLAYBACK_SPEEDS } from '../../src/data/timeline/clock.ts';
import { gridIndexAtOrBefore } from '../../src/data/timeline/ticks.ts';

/**
 * The site's playback speeds at which the panel's video plays along with the
 * clock (videoSync follow mode). Faster ones hold paused frames, which the
 * paused shots check.
 */
export function followSpeeds(speeds = PLAYBACK_SPEEDS) {
  return speeds.filter(follows);
}

/**
 * The p95 drift a speed may show: videoSync's own re-seek tolerance, plus half
 * the scrubber's step (the clock is read from the scrubber, to its step).
 */
export function driftLimit(speed, fps, scrubStepS) {
  if (!(scrubStepS >= 0)) throw new Error(`scrubber step ${scrubStepS}: not a step`);
  return driftTolerance(speed, fps) + scrubStepS / 2;
}

/** The page size camera_check opens its pages at, unless --viewport says otherwise. */
export const DEFAULT_VIEWPORT = '1600x1000';

/**
 * `WxH` in CSS pixels → { width, height }. A small viewport lets a software renderer (SwiftShader)
 * draw the twin fast enough that the playback clock keeps real time, so the panel's video-follows-
 * clock logic can be measured without a GPU (the drift judge still checks the clock rate it reached).
 */
export function parseViewport(spec) {
  const m = /^(\d+)x(\d+)$/.exec(String(spec));
  const width = m ? Number(m[1]) : NaN;
  const height = m ? Number(m[2]) : NaN;
  if (!(width >= 64 && height >= 64))
    throw new Error(`viewport ${spec}: not WxH with both at least 64`);
  return { width, height };
}

/** Fewest in-clip samples for a p95: below 20 it is the maximum. */
export const MIN_SAMPLES = 20;

/** The longest IR clip (the most samples at the fastest speed), with the stream's fps. */
export function longestIrClip(stream) {
  const ir = stream.clips.filter((c) => c.channels.ir);
  if (!ir.length) return null;
  const c = ir.reduce((a, b) => (b.durationS > a.durationS ? b : a));
  return { id: c.id, t0: c.t0, durationS: c.durationS, fps: stream.fps };
}

/** The apartment's stream manifest in a site build (src/data/home/apartments.ts streamPathFor). */
export function streamFile(apartment, runId = 'wing_night') {
  return `renders/stream/${runId}_${apartment}/stream.json`;
}

/**
 * Deep link to a paused moment in an apartment's twin, seen from the ceiling
 * camera, in still mode: a paused scene renders on demand only and would
 * never report itself ready (SceneCanvas, as tools/lib/shotPlan.mjs).
 */
export function cameraShotUrl(baseUrl, t, apartment) {
  const base = baseUrl.endsWith('/') ? baseUrl : `${baseUrl}/`;
  return `${base}#/twin?apt=${apartment}&t=${t}&paused=1&view=camera&still=1`;
}

/** The IR clip that holds recording time t (as the web's clipAt), with the stream's fps; null outside every clip. */
export function clipAt(stream, t) {
  const c = stream.clips.find((c) => c.channels.ir && t >= c.t0 && t < c.t0 + c.durationS);
  return c ? { id: c.id, t0: c.t0, durationS: c.durationS, fps: stream.fps } : null;
}

/** One moment per IR clip: its middle, to 0.1 s. */
export function clipMoments(stream) {
  return stream.clips
    .filter((c) => c.channels.ir)
    .map((c) => Math.round((c.t0 + c.durationS / 2) * 10) / 10);
}

/**
 * Drift statistics of `{ t, videoTime }` samples against a clip's timing:
 * drift = videoTime − (t − t0), ignoring samples taken just after a loop
 * wrap (t jumped back) or outside the clip.
 */
export function driftStats(samples, { t0, durationS }) {
  const drifts = [];
  // Recording time the clock advanced over the samples (loop wraps excluded).
  let advancedS = 0;
  for (let i = 1; i < samples.length; i += 1) {
    if (samples[i].t > samples[i - 1].t) advancedS += samples[i].t - samples[i - 1].t;
  }
  for (let i = 1; i < samples.length; i += 1) {
    const s = samples[i];
    const prev = samples[i - 1];
    if (s.t < prev.t) continue; // loop wrap: the video re-seeks
    if (s.t < t0 || s.t >= t0 + durationS) continue;
    drifts.push(Math.abs(s.videoTime - (s.t - t0)));
  }
  const sorted = [...drifts].sort((a, b) => a - b);
  const at = (p) =>
    sorted.length
      ? sorted[Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1)]
      : NaN;
  return {
    samples: drifts.length,
    advancedS,
    p50: at(50),
    p95: at(95),
    max: sorted.length ? sorted[sorted.length - 1] : NaN,
  };
}

/**
 * Pass if the clock really played (advanced at least `minAdvanceS` of
 * recording time; a paused clock would trivially "match"), there are enough
 * samples in the clip for a p95, and the 95th-percentile drift is within
 * `limitS` seconds (driftLimit).
 */
export function driftVerdict(stats, { limitS, minAdvanceS = 1, minSamples = MIN_SAMPLES }) {
  if (!Number.isFinite(limitS)) throw new Error(`drift limit ${limitS}: not a limit`);
  if (stats.samples === 0) return ['no samples while the clip played'];
  const fail = [];
  if (!(stats.advancedS >= minAdvanceS)) {
    fail.push(`the clock advanced only ${(stats.advancedS ?? 0).toFixed(2)} s (not playing?)`);
  }
  if (stats.samples < minSamples)
    fail.push(`only ${stats.samples} samples in the clip (a p95 needs ${minSamples})`);
  if (stats.p95 > limitS) fail.push(`p95 drift ${stats.p95.toFixed(3)} s > ${limitS.toFixed(3)} s`);
  return fail;
}

/**
 * How many frames a paused panel's video is from the frame captured at t
 * within its clip (the panel holds the middle of that frame, see videoSync
 * holdTarget). Infinity when there is no video.
 */
export function heldFrameError(videoTime, t, { t0, fps, durationS }) {
  if (videoTime === null || videoTime === undefined) return Infinity;
  const frames = Math.round(durationS * fps);
  const i = Math.min(frames - 1, Math.max(0, gridIndexAtOrBefore(t, t0, fps)));
  return Math.abs(videoTime - (i + 0.5) / fps) * fps;
}
