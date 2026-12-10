import { describe, expect, it } from 'vitest';
import perceptionUrl from '../../../../fixtures/recordings/wing_night_apt-1_perception.json.gz?inline';
import type { PerceptionTiming } from '@/data/contract';
import { createRecordingCache } from '@/data/feeds/recordingCache';
import { jsonAsset } from '@/test/fixtures';
import { parsePerceptionRecording } from './recording';
import { perceptionTimingFile } from './stores';
import { frameLatencies, parsePerceptionTiming } from './timing';

const night = parsePerceptionRecording(await jsonAsset(perceptionUrl));
/** A timing file for the night, as vigil_wing_record writes it beside the perception. */
const timing: PerceptionTiming = {
  recording: night.recording,
  frames: night.frames.map((f, i) => ({ t: f.t, latencyMs: 40 + i })),
};

describe('perception timing', () => {
  it('reads a timing file and gives the latency of every perception frame, in order', () => {
    const parsed = parsePerceptionTiming(JSON.parse(JSON.stringify(timing)));
    expect(parsed).toEqual(timing);
    expect(frameLatencies(night, parsed)).toEqual(night.frames.map((_, i) => 40 + i));
  });

  it('checks the file strictly', () => {
    expect(() => parsePerceptionTiming({ recording: 'x', frames: [] })).toThrow(/frames is empty/);
    expect(() => parsePerceptionTiming({ recording: 'x', frames: [{ t: 0 }] })).toThrow(
      /frames\[0\]\.latencyMs is not a number/,
    );
    const back = {
      recording: 'x',
      frames: [
        { t: 1, latencyMs: 5 },
        { t: 0, latencyMs: 5 },
      ],
    };
    expect(() => parsePerceptionTiming(back)).toThrow(/back in time/);
  });

  it('is the timing of that perception file only: same recording, one entry per frame at its time', () => {
    expect(() => frameLatencies(night, { ...timing, recording: 'day' })).toThrow(/is for "day"/);
    expect(() => frameLatencies(night, { ...timing, frames: timing.frames.slice(1) })).toThrow(
      /frames, the perception/,
    );
    const shifted = timing.frames.map((f, i) => (i === 3 ? { ...f, t: f.t + 1 } : f));
    expect(() => frameLatencies(night, { ...timing, frames: shifted })).toThrow(/frame 3 is at/);
  });

  it('a perception file written before the timing file (latencyMs in every frame) still reads', async () => {
    const raw = await jsonAsset<{ frames: object[] }>(perceptionUrl);
    const old = { ...raw, frames: raw.frames.map((f) => ({ ...f, latencyMs: 63.5 })) };
    expect(parsePerceptionRecording(old).frames).toHaveLength(night.frames.length);
  });

  it('loads beside the perception file; a site without one has none (absent, not an error)', async () => {
    const url = '/recordings/wing_night_apt-1_perception_timing.json.gz';
    const answer = (status: number, body: string) => () =>
      Promise.resolve(
        new Response(body, { status, headers: { 'content-type': 'application/json' } }),
      );
    const deps = { sha256Of: () => Promise.resolve(null), cache: createRecordingCache(2) };
    const got = await perceptionTimingFile(url, {
      ...deps,
      fetchImpl: answer(200, JSON.stringify(timing)),
    });
    expect(got).toEqual(timing);
    expect(await perceptionTimingFile(url, { ...deps, fetchImpl: answer(404, '') })).toBeNull();
  });
});
