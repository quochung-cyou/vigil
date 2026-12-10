import { describe, expect, it } from 'vitest';
import { driftTolerance, MAX_RATE } from '../../src/dashboard/apartment/pov/followMode.ts';
import { PLAYBACK_SPEEDS } from '../../src/data/timeline/clock.ts';
import {
  cameraShotUrl,
  clipAt,
  clipMoments,
  driftLimit,
  driftStats,
  driftVerdict,
  followSpeeds,
  heldFrameError,
  DEFAULT_VIEWPORT,
  longestIrClip,
  MIN_SAMPLES,
  parseViewport,
  streamFile,
} from './cameraCheck.mjs';

// The shape of an apartment's stream.json (vigil-stream/2): IR clips around
// episodes, one of them a hero clip, and a clip without IR.
const stream = {
  fps: 10,
  clips: [
    { id: 'episode-apt-1-1p1', t0: 58.5, durationS: 70.1, channels: { ir: {} } },
    { id: 'hero', t0: 140.4, durationS: 22.1, channels: { ir: {} } },
    { id: 'episode-apt-1-1p2', t0: 167.0, durationS: 40.0, channels: { ir: {} } },
    { id: 'seg-only', t0: 300.0, durationS: 10.0, channels: { seg: {} } },
  ],
};

describe('heldFrameError', () => {
  const s = { t0: 0, fps: 5, durationS: 420 };
  it('is zero on the held frame and counts frames otherwise', () => {
    expect(heldFrameError(137.1, 137, s)).toBeCloseTo(0, 9);
    expect(heldFrameError(137.3, 137, s)).toBeCloseTo(1, 9);
    expect(heldFrameError(null, 137, s)).toBe(Infinity);
  });

  it('counts from the clip start', () => {
    const c = clipAt(stream, 150);
    expect(heldFrameError(9.65, 150, c)).toBeCloseTo(0, 9);
  });
});

describe('stream files and links', () => {
  it('names the apartment stream the web loads', () => {
    expect(streamFile('apt-1')).toBe('renders/stream/wing_night_apt-1/stream.json');
  });

  it('links to the paused moment in that apartment, in the camera view', () => {
    expect(cameraShotUrl('http://localhost:4400', 137, 'apt-1')).toBe(
      'http://localhost:4400/#/twin?apt=apt-1&t=137&paused=1&view=camera&still=1',
    );
  });
});

describe('clipAt and clipMoments', () => {
  it('finds the IR clip that holds t, and none in a gap or a clip without IR', () => {
    expect(clipAt(stream, 60)?.id).toBe('episode-apt-1-1p1');
    expect(clipAt(stream, 150)).toEqual({ id: 'hero', t0: 140.4, durationS: 22.1, fps: 10 });
    expect(clipAt(stream, 130)).toBeNull();
    expect(clipAt(stream, 305)).toBeNull();
  });

  it('takes one moment in the middle of every IR clip', () => {
    expect(clipMoments(stream)).toEqual([93.6, 151.5, 187]);
    for (const t of clipMoments(stream)) expect(clipAt(stream, t)).not.toBeNull();
  });
});

describe('driftStats', () => {
  const timing = { t0: 0, durationS: 420 };

  it('measures |video − (t − t0)|', () => {
    const samples = [0, 1, 2, 3].map((i) => ({
      t: 10 + i,
      videoTime: 10 + i + (i === 3 ? 0.5 : 0.1),
    }));
    const s = driftStats(samples, timing);
    expect(s.samples).toBe(3);
    expect(s.p50).toBeCloseTo(0.1, 9);
    expect(s.max).toBeCloseTo(0.5, 9);
  });

  it('skips a loop wrap and samples outside the clip', () => {
    const samples = [
      { t: 419, videoTime: 419 },
      { t: 0.2, videoTime: 418.9 }, // wrapped: the video re-seeks next tick
      { t: 0.4, videoTime: 0.4 },
      { t: 430, videoTime: 419.9 },
    ];
    expect(driftStats(samples, timing).samples).toBe(1);
  });
});

describe('driftStats advance', () => {
  it('sums the recording time the clock moved, ignoring a wrap', () => {
    const samples = [
      { t: 10, videoTime: 10 },
      { t: 10.4, videoTime: 10.4 },
      { t: 0.2, videoTime: 0.2 },
      { t: 0.6, videoTime: 0.6 },
    ];
    expect(driftStats(samples, { t0: 0, durationS: 420 }).advancedS).toBeCloseTo(0.8, 9);
  });
});

describe('driftVerdict', () => {
  const limitS = 0.3;
  it('passes within the limit and fails without samples or beyond it', () => {
    expect(driftVerdict({ samples: 40, advancedS: 8, p95: 0.2 }, { limitS })).toEqual([]);
    expect(driftVerdict({ samples: 40, advancedS: 8, p95: 0.31 }, { limitS })).toEqual([
      'p95 drift 0.310 s > 0.300 s',
    ]);
    expect(driftVerdict({ samples: 0, advancedS: 0, p95: NaN }, { limitS })).toHaveLength(1);
  });

  it('fails a paused clock even when the video matches it', () => {
    expect(driftVerdict({ samples: 140, advancedS: 0, p95: 0.1 }, { limitS })).toEqual([
      'the clock advanced only 0.00 s (not playing?)',
    ]);
  });

  it('needs enough samples for a p95, and an explicit limit', () => {
    expect(driftVerdict({ samples: MIN_SAMPLES - 1, advancedS: 8, p95: 0.1 }, { limitS })).toEqual([
      `only ${MIN_SAMPLES - 1} samples in the clip (a p95 needs ${MIN_SAMPLES})`,
    ]);
    expect(driftVerdict({ samples: MIN_SAMPLES, advancedS: 8, p95: 0.1 }, { limitS })).toEqual([]);
    expect(() => driftVerdict({ samples: 40, advancedS: 8, p95: 0.1 }, {})).toThrow();
  });
});

describe('the speeds and limits the drift check plays', () => {
  it("plays every site speed the video follows, from clock.ts's list", () => {
    expect(followSpeeds()).toEqual(PLAYBACK_SPEEDS.filter((s) => s <= MAX_RATE));
    expect(followSpeeds()).toEqual([1, 4, 16]);
    // A speed added to the site is checked if the video follows it, and not if it holds.
    expect(followSpeeds([1, 2, 4, 16, 32, 64])).toEqual([1, 2, 4, 16]);
  });

  it("allows videoSync's re-seek tolerance plus half the scrubber step", () => {
    expect(driftLimit(1, 10, 0.1)).toBeCloseTo(0.3, 12);
    expect(driftLimit(4, 10, 0.1)).toBeCloseTo(0.3, 12);
    expect(driftLimit(16, 10, 0.1)).toBeCloseTo(32 / 60 + 0.05, 12);
    for (const speed of followSpeeds())
      expect(driftLimit(speed, 10, 0.1)).toBe(driftTolerance(speed, 10) + 0.05);
    expect(() => driftLimit(4, 10, NaN)).toThrow();
  });

  it('plays the longest IR clip', () => {
    expect(longestIrClip(stream)).toEqual({
      id: 'episode-apt-1-1p1',
      t0: 58.5,
      durationS: 70.1,
      fps: 10,
    });
    expect(longestIrClip({ fps: 10, clips: [stream.clips[3]] })).toBeNull();
  });
});

describe('the page size', () => {
  it('reads WxH, defaulting to the 1600x1000 the check has always used', () => {
    expect(parseViewport(DEFAULT_VIEWPORT)).toEqual({ width: 1600, height: 1000 });
    expect(parseViewport('480x300')).toEqual({ width: 480, height: 300 });
  });

  it('rejects anything else', () => {
    for (const bad of [
      '480',
      '480x',
      'x300',
      '480X300',
      '48x300',
      '480x30',
      '-480x300',
      '480x300px',
    ]) {
      expect(() => parseViewport(bad)).toThrow();
    }
  });
});
