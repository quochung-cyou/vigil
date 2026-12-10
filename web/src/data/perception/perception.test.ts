import { describe, expect, it } from 'vitest';
import reportText from '../../../public/perception/report.json?raw';
import nightUrl from '../../../../fixtures/recordings/wing_night_apt-1.json.gz?inline';
import perceptionUrl from '../../../../fixtures/recordings/wing_night_apt-1_perception.json.gz?inline';
import type { PerceptionFrame, PersonState, Recording } from '@/data/contract';
import { jsonAsset } from '@/test/fixtures';
import {
  histogram,
  maxPeoplePerFrame,
  metric,
  percentile,
  realResultFor,
  summarizeRound,
} from './derive';
import { frameIndexAtOrBefore, frameIndexForVideo, videoFrameTime } from './frameLookup';
import { parsePerceptionRecording } from './recording';
import { parsePerceptionScores } from './scores';
import { perceptionFor } from './stores';

const night = parsePerceptionRecording(await jsonAsset(perceptionUrl));
/** Id of the recording the perception was made for (the Twin's night). */
const recordingId = (await jsonAsset<Recording>(nightUrl)).meta.id;
const scores = parsePerceptionScores(JSON.parse(reportText));

describe('frame lookup by video time', () => {
  // Perception at 5 Hz, video at 10 fps; float32 times as in the files.
  const frames = [0, 0.2, 0.4, 0.6].map((t) => ({ t: Math.fround(t) }));

  it('quantizes currentTime to the video frame on screen', () => {
    expect(videoFrameTime(0.39, 0, 10)).toBeCloseTo(0.3, 9);
    expect(videoFrameTime(0.4, 0, 10)).toBeCloseTo(0.4, 9);
    expect(videoFrameTime(0.05, 2, 10)).toBeCloseTo(2, 9);
  });

  it('shows the latest perception frame at or before the video frame, never a later one', () => {
    expect(frameIndexForVideo(frames, 0.0, 0, 10)).toBe(0);
    expect(frameIndexForVideo(frames, 0.15, 0, 10)).toBe(0); // video frame 0.1 → perception 0.0
    expect(frameIndexForVideo(frames, 0.2, 0, 10)).toBe(1); // 0.2 vs float32 0.2000000029
    expect(frameIndexForVideo(frames, 0.39, 0, 10)).toBe(1); // video 0.3 → perception 0.2
    expect(frameIndexForVideo(frames, 0.4, 0, 10)).toBe(2);
    expect(frameIndexForVideo(frames, 9, 0, 10)).toBe(3);
  });

  it('is −1 before the first analysed frame', () => {
    expect(frameIndexAtOrBefore([{ t: 1 }], 0.5)).toBe(-1);
    expect(frameIndexForVideo([{ t: 1 }], 0.95, 0, 10)).toBe(-1);
  });

  it('finds the night frames of the bed exit and the fall by video time', () => {
    // The first frame perceived sitting on the bed edge and on the floor, wherever they fall
    // in the night: from half a video frame in, and from the next video frame (still before
    // the next analysed frame).
    const moments: readonly (readonly PersonState[])[] = [
      ['SittingOnBedEdge'],
      ['LyingOnFloor', 'SittingOnFloor'],
    ];
    const period = 1 / night.spec.rateHz;
    for (const states of moments) {
      const i = night.frames.findIndex((f) => states.includes(f.residentState));
      expect(i, states.join('/')).toBeGreaterThan(0);
      const t = night.frames[i]!.t;
      expect(frameIndexForVideo(night.frames, t + 0.05, 0, 10)).toBe(i);
      expect(frameIndexForVideo(night.frames, t + period - 0.01, 0, 10)).toBe(i);
    }
  });
});

describe('perception recording', () => {
  it('reads the night: spec with bigint counts, 5 Hz frames in order', () => {
    expect(night.recording).toBe(recordingId);
    expect(typeof night.spec.params).toBe('bigint');
    expect(night.spec.keypoints).toHaveLength(14);
    expect(night.frames.length).toBeGreaterThan(100);
    const dt = (night.frames[1]?.t ?? 0) - (night.frames[0]?.t ?? 0);
    expect(dt).toBeCloseTo(1 / night.spec.rateHz, 3);
  });

  /**
   * Correctness test, CPU-bound: measured up to 17.4 s at host load 280-318.
   *
   * It gunzips and parses the night's perception file twice, so its time
   * follows the host's load. Measured 2026-11-15 at nice 19 with no timeout
   * (min / median / max):
   * - 10 runs with three other test files, load 280-318: 4.9 / 7.9 / 17.4 s;
   * - 10 runs, load 160-166: 0.9 / 1.8 / 3.7 s;
   * - two full suite runs, load 275-277: 6.1 and 6.3 s.
   * It timed out at vitest's 5 s default in verifies at load 209-250, and ran
   * in 0.7 s once at load 242. The limit is 3x the worst, 17.4 s, rounded up.
   * Logs: code/target-queue/out/web-slow-three-standalone.log,
   * web-slow-four-standalone.log, web-full-suite-1.log and -2.log.
   */
  const PERCEPTION_TWICE_TIMEOUT_MS = 55_000;

  it(
    'rejects a person with the wrong keypoint count and frames out of order',
    async () => {
      const raw = await jsonAsset<{ frames: PerceptionFrame[] }>(perceptionUrl);
      const withPerson = raw.frames.find((f) => f.people.length > 0);
      withPerson?.people[0]?.keypoints.pop();
      expect(() => parsePerceptionRecording(raw)).toThrow(/keypoints/);
      const swapped = await jsonAsset<{ frames: PerceptionFrame[] }>(perceptionUrl);
      (swapped.frames[1] as PerceptionFrame).t = -1;
      expect(() => parsePerceptionRecording(swapped)).toThrow(/back in time/);
    },
    PERCEPTION_TWICE_TIMEOUT_MS,
  );

  it('is used only for the recording it was written for', () => {
    const ready = { status: 'ready' as const, recording: night, error: null };
    expect(perceptionFor(recordingId, ready).recording).toBe(night);
    const other = perceptionFor('day', ready);
    expect(other.recording).toBeNull();
    expect(other.status).toBe('error');
    expect(perceptionFor(null, ready).status).toBe('idle');
  });
});

describe('perception scores', () => {
  it('reads the synced report', () => {
    expect(scores.eval.variants.map((v) => v.variant)).toEqual(['fp32', 'int8']);
    expect(scores.events.map((e) => e.variant).sort()).toEqual(['fp32', 'int8']);
    expect(typeof scores.eval.spec.macs).toBe('bigint');
    expect(scores.validation.rounds[0]?.round).toBe(1);
    expect(scores.models.every((m) => m.bytes > 0)).toBe(true);
  });

  it('rejects a report not written by the sync tool', () => {
    expect(() => parsePerceptionScores({ ...JSON.parse(reportText), generator: 'hand' })).toThrow(
      /expected tools\/perception\/sync_web.py/,
    );
  });

  it('names UR Fall metrics strictly', () => {
    const int8 = realResultFor(scores.eval.realDataset, 'int8');
    expect(int8).not.toBeNull();
    expect(metric(int8?.metrics ?? [], 'sequences')).toBeGreaterThan(0);
    expect(() => metric(int8?.metrics ?? [], 'no such metric')).toThrow();
  });
});

describe('derive', () => {
  it('histogram bins are aligned and cover every value', () => {
    const bins = histogram([26, 29.9, 30, 61, 62], 10);
    expect(bins.map((b) => [b.x0, b.count])).toEqual([
      [20, 2],
      [30, 1],
      [40, 0],
      [50, 0],
      [60, 2],
    ]);
    expect(bins.reduce((a, b) => a + b.count, 0)).toBe(5);
    expect(histogram([], 10)).toEqual([]);
  });

  it('percentile is nearest-rank', () => {
    expect(percentile([5, 1, 3, 2, 4], 0.5)).toBe(3);
    expect(percentile([5, 1, 3, 2, 4], 0.95)).toBe(5);
    expect(percentile([7], 0)).toBe(7);
  });

  it('max people per frame on the night', () => {
    expect(maxPeoplePerFrame(night.frames)).toBeGreaterThanOrEqual(1);
  });

  it('round summary: round 1 is improved by a change, the last round is not', () => {
    const rounds = scores.validation.rounds.map(summarizeRound);
    const first = rounds[0];
    const last = rounds[rounds.length - 1];
    expect(first?.improved).toBe(true);
    expect(first && first.best < first.candidate.cost).toBe(true);
    expect(last?.improved).toBe(false);
  });
});
