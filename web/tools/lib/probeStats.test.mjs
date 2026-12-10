import { describe, expect, it } from 'vitest';
import {
  blankRuns,
  DEFAULT_LIMITS,
  frameStats,
  growth,
  inWindow,
  percentile,
  sceneContexts,
  verdict,
} from './probeStats.mjs';

describe('percentile', () => {
  it('uses nearest rank', () => {
    const s = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    expect(percentile(s, 50)).toBe(5);
    expect(percentile(s, 95)).toBe(10);
    expect(percentile(s, 0)).toBe(1);
    expect(Number.isNaN(percentile([], 50))).toBe(true);
  });
});

describe('frameStats', () => {
  it('reports a steady 60 Hz stream with no hitches', () => {
    const ts = Array.from({ length: 61 }, (_, i) => i * (1000 / 60));
    const f = frameStats(ts);
    expect(f.frames).toBe(60);
    expect(f.fps).toBeCloseTo(60, 6);
    expect(f.p95Ms).toBeCloseTo(16.667, 2);
    expect(f.hitches).toBe(0);
    expect(f.severe).toBe(0);
  });

  it('counts one 150 ms stall as a hitch and a severe stall', () => {
    const ts = [0, 16, 32, 182, 198];
    const f = frameStats(ts);
    expect(f.maxMs).toBe(150);
    expect(f.hitches).toBe(1);
    expect(f.severe).toBe(1);
  });
});

describe('inWindow', () => {
  it('keeps values in [start, end)', () => {
    expect(inWindow([1, 2, 3, 4], 2, 4)).toEqual([2, 3]);
    expect(inWindow([{ t: 5 }, { t: 9 }], 0, 6, (v) => v.t)).toEqual([{ t: 5 }]);
  });
});

describe('blankRuns', () => {
  it('finds a dark run relative to the normal scene', () => {
    const lumas = [80, 82, 79, 3, 2, 81, 80, 78, 1, 80];
    const caps = lumas.map((luma, i) => ({ tMs: i * 100, luma }));
    const b = blankRuns(caps);
    expect(b.runs).toHaveLength(2);
    expect(b.runs[0]).toMatchObject({ startMs: 300, endMs: 400, frames: 2, minLuma: 2 });
    expect(b.runs[1]).toMatchObject({ startMs: 800, frames: 1 });
  });

  it('does not flag a scene that is uniformly dim', () => {
    const caps = Array.from({ length: 20 }, (_, i) => ({ tMs: i, luma: 20 + (i % 3) }));
    expect(blankRuns(caps).runs).toHaveLength(0);
  });

  it('flags a run that lasts to the end of the captures', () => {
    const caps = [50, 50, 50, 0].map((luma, i) => ({ tMs: i, luma }));
    expect(blankRuns(caps).runs).toEqual([{ startMs: 3, endMs: 3, frames: 1, minLuma: 0 }]);
  });
});

describe('growth', () => {
  it('subtracts per key', () => {
    expect(growth({ texture: 10, buffer: 4 }, { texture: 13, buffer: 4 })).toEqual({
      texture: 3,
      buffer: 0,
    });
  });
});

function phase(overrides = {}) {
  return {
    name: 'play',
    steady: true,
    frames: { p95Ms: 16.7, p99Ms: 17, maxMs: 18, severe: 0, hitches: 0 },
    longTasks: { count: 0, maxMs: 0 },
    gpu: {
      compiles: 0,
      created: { texture: 0, buffer: 0, framebuffer: 0 },
      liveGrowth: { texture: 0, buffer: 0 },
      drawsPerFrame: 600,
    },
    blank: { medianLuma: 80, runs: [] },
    canvasesRemoved: 0,
    resizes: 0,
    ...overrides,
  };
}

const BLANK = { medianLuma: 80, runs: [{ startMs: 1200, endMs: 1300, frames: 2, minLuma: 1 }] };

describe('verdict', () => {
  const ok = { contexts: { created: 1, lost: 0 }, phases: [phase()] };

  it('passes a clean report', () => {
    expect(verdict(ok)).toEqual([]);
  });

  it('fails on context loss, extra contexts and blank frames', () => {
    const r = { ...ok, contexts: { created: 2, lost: 1 }, phases: [phase({ blank: BLANK })] };
    const f = verdict(r);
    expect(f.some((m) => m.includes('context lost'))).toBe(true);
    expect(f.some((m) => m.includes('2 scene WebGL contexts'))).toBe(true);
    expect(f.some((m) => m.includes('blank run'))).toBe(true);
  });

  it('fails steady playback that stalls, compiles shaders or reallocates', () => {
    const r = {
      ...ok,
      phases: [
        phase({
          frames: { p95Ms: 40, p99Ms: 120, maxMs: 300, severe: 3, hitches: 5 },
          longTasks: { count: 2, maxMs: 90 },
          gpu: { ...phase().gpu, compiles: 4, created: { framebuffer: 6 } },
          resizes: 1,
        }),
      ],
    };
    const f = verdict(r);
    for (const needle of [
      'p95',
      'p99',
      'stall',
      'long task',
      'shader compile',
      'framebuffer',
      'resized',
    ]) {
      expect(f.some((m) => m.includes(needle))).toBe(true);
    }
  });

  it('allows some hitches while interacting but not long freezes', () => {
    const mild = phase({
      name: 'views',
      steady: false,
      frames: { p95Ms: 30, p99Ms: 60, maxMs: 120, severe: 1, hitches: 3 },
    });
    expect(verdict({ ...ok, phases: [mild] })).toEqual([]);
    const frozen = phase({
      name: 'views',
      steady: false,
      frames: { p95Ms: 30, p99Ms: 60, maxMs: 900, severe: 1, hitches: 3 },
    });
    expect(verdict({ ...ok, phases: [frozen] }).some((m) => m.includes('longest frame'))).toBe(
      true,
    );
  });

  it('fails a GPU-object leak beyond tolerance, on leak-checked phases only', () => {
    const tol = DEFAULT_LIMITS.leakTolerance.texture;
    const grown = (n) => ({ ...phase().gpu, liveGrowth: { texture: n } });
    const atTol = phase({ name: 'play-c', leakCheck: true, gpu: grown(tol) });
    expect(verdict({ ...ok, phases: [atTol] })).toEqual([]);
    const over = phase({ name: 'play-c', leakCheck: true, gpu: grown(tol + 1) });
    expect(verdict({ ...ok, phases: [over] })).toEqual([
      `[play-c] live textures grew by ${tol + 1} over a full loop (leak; tolerance ${tol})`,
    ]);
    // First-time uploads in other phases are not leaks.
    expect(verdict({ ...ok, phases: [phase({ gpu: grown(tol + 50) })] })).toEqual([]);
  });

  it('fails alloc-free phases that create GPU objects or compile', () => {
    const views = phase({
      name: 'views',
      steady: false,
      allocFree: true,
      gpu: { ...phase().gpu, compiles: 2, created: { texture: 0, buffer: 105, framebuffer: 0 } },
    });
    expect(verdict({ ...ok, phases: [views] })).toEqual([
      '[views] must only switch visibility, but created 105 buffer(s), 2 compile(s)',
    ]);
  });

  it('expects blanks and a context loss only where the probe forced them', () => {
    const loss = phase({ name: 'context-loss', steady: false, expectBlank: true, blank: BLANK });
    const forced = { ...ok, contexts: { created: 1, lost: 1, forced: 1 }, phases: [loss] };
    expect(verdict(forced)).toEqual([]);
    const extra = { ...forced, contexts: { created: 1, lost: 2, forced: 1 } };
    expect(verdict(extra)).toEqual(['scene WebGL context lost 1 time(s) (the 3D view goes black)']);
  });

  it('accepts one fresh canvas per forced loss, replaced during the loss phase', () => {
    const loss = phase({
      name: 'context-loss',
      steady: false,
      expectBlank: true,
      blank: BLANK,
      canvasesRemoved: 1,
    });
    const recovered = { ...ok, contexts: { created: 2, lost: 1, forced: 1 }, phases: [loss] };
    expect(verdict(recovered)).toEqual([]);
    const remountedLater = { ...recovered, phases: [loss, phase({ canvasesRemoved: 1 })] };
    expect(verdict(remountedLater)).toEqual([
      '[play] a canvas was removed 1 time(s) (scene unmounted)',
    ]);
    const tooMany = { ...recovered, contexts: { created: 3, lost: 1, forced: 1 } };
    expect(verdict(tooMany)[0]).toContain('3 scene WebGL contexts');
  });

  it('fails a recovery that stays black or draws nothing, without judging its pacing', () => {
    const slow = { p95Ms: 300, p99Ms: 900, maxMs: 2000, severe: 5, hitches: 9 };
    const recovered = phase({ name: 'recovered', steady: false, pacing: false, frames: slow });
    expect(verdict({ ...ok, phases: [recovered] })).toEqual([]);
    const black = phase({ ...recovered, blank: BLANK, gpu: { ...phase().gpu, drawsPerFrame: 0 } });
    const f = verdict({ ...ok, phases: [black] });
    expect(f.some((m) => m.includes('drew nothing'))).toBe(true);
    expect(f.some((m) => m.includes('blank run'))).toBe(true);
  });
});

describe('blankRuns with a reference', () => {
  it('flags a phase that stays dark throughout (not quite black: vignette, JPEG noise)', () => {
    const caps = Array.from({ length: 10 }, (_, i) => ({ tMs: i, luma: 12 }));
    expect(blankRuns(caps).runs).toHaveLength(0);
    expect(blankRuns(caps, { reference: 80 }).runs).toEqual([
      { startMs: 0, endMs: 9, frames: 10, minLuma: 12 },
    ]);
  });

  it('flags true black even without a reference (absolute floor)', () => {
    const caps = Array.from({ length: 4 }, (_, i) => ({ tMs: i, luma: 2 }));
    expect(blankRuns(caps).runs).toHaveLength(1);
  });
});

describe('verdict on render tiers', () => {
  it('names a tier change inside steady playback as the cause, but not one in warm-up', () => {
    const ok = { contexts: { created: 1, lost: 0 } };
    const mid = phase({ name: 'play-b', qualityFrom: 'medium', quality: 'low' });
    expect(verdict({ ...ok, phases: [mid] })).toEqual([
      '[play-b] render tier changed medium>low during steady playback (effects rebuilt mid-play)',
    ]);
    const warm = phase({ name: 'warmup', steady: false, qualityFrom: 'high', quality: 'low' });
    expect(verdict({ ...ok, phases: [warm] })).toEqual([]);
  });
});

describe('verdict on the scenario itself', () => {
  it('fails when a scripted control is missing from the page', () => {
    const r = { contexts: { created: 1, lost: 0 }, phases: [], missingControls: ['Camera'] };
    expect(verdict(r)).toEqual(['scenario control "Camera" not found on the page']);
  });
});

describe('sceneContexts', () => {
  it('separates the page scene canvas from detached helper contexts', () => {
    const c = sceneContexts({
      list: [{ inDocument: true }, { inDocument: false }],
      lostIndex: [1],
    });
    expect(c).toEqual({ created: 1, lost: 0, helpers: 1, helpersLost: 1 });
    expect(verdict({ contexts: c, phases: [] })).toEqual([]);
  });

  it('reports a lost scene context as the black-screen failure', () => {
    const c = sceneContexts({ list: [{ inDocument: true }], lostIndex: [0] });
    expect(verdict({ contexts: c, phases: [] })).toEqual([
      'scene WebGL context lost 1 time(s) (the 3D view goes black)',
    ]);
  });
});
