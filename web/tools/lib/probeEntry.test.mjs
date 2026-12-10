import { describe, expect, it } from 'vitest';
import {
  alignRequests,
  contextsSince,
  ENTRY_LIMITS,
  entryLimitsFor,
  entryReport,
  entryVerdict,
  formatEntry,
  longTaskSummary,
  networkSummary,
  requestCategory,
} from './probeEntry.mjs';

const SITE = 'https://example.test/';

describe('requestCategory', () => {
  it('names what the site fetches', () => {
    expect(requestCategory(`${SITE}humans/resident_female_lod1.glb`)).toBe('human-glb');
    expect(requestCategory(`${SITE}hardware/robot.glb`)).toBe('glb');
    expect(requestCategory(`${SITE}renders/stream/apt-1/ir.mp4`)).toBe('video');
    expect(requestCategory(`${SITE}renders/stream/apt-1/stream.json`)).toBe('render-json');
    expect(requestCategory(`${SITE}recordings/wing_night.json.gz`)).toBe('recording');
    expect(requestCategory(`${SITE}recordings/manifest.json`)).toBe('recording');
    expect(requestCategory(`${SITE}tenants/api/v1/t/demo.json`)).toBe('json');
    expect(requestCategory(`${SITE}assets/index-abc.js`)).toBe('script');
    expect(requestCategory(`${SITE}assets/index-abc.css`)).toBe('style');
    expect(requestCategory(`${SITE}assets/inter.woff2`)).toBe('font');
    expect(requestCategory(SITE, 'text/html')).toBe('document');
    expect(requestCategory('data:image/png;base64,AAAA')).toBe('inline');
    expect(requestCategory(`${SITE}api/v1/health`, 'application/x-unknown')).toBe('other');
  });
});

describe('networkSummary', () => {
  const reqs = [
    { category: 'script', startMs: 0, finishedMs: 50, transferBytes: 100, decodedBytes: 300 },
    { category: 'script', startMs: 0, finishedMs: 80, transferBytes: 10, decodedBytes: 30 },
    {
      category: 'human-glb',
      startMs: 90,
      finishedMs: 900,
      transferBytes: 1000,
      decodedBytes: 1000,
    },
    { category: 'video', startMs: 100, finishedMs: null, transferBytes: 0, decodedBytes: 0 },
    {
      category: 'json',
      startMs: 10,
      finishedMs: 20,
      transferBytes: 5,
      decodedBytes: 5,
      failed: true,
    },
  ];
  it('sums finished requests per kind and overall', () => {
    const s = networkSummary(reqs);
    expect(s.total).toEqual({ count: 3, transferBytes: 1110, decodedBytes: 1330 });
    expect(s.by.script).toEqual({ count: 2, transferBytes: 110, decodedBytes: 330 });
    expect(s.by.video).toBeUndefined();
    expect(s.by.json).toBeUndefined();
  });
  it('leaves out what finished after untilMs', () => {
    const s = networkSummary(reqs, { untilMs: 100 });
    expect(s.total.count).toBe(2);
    expect(s.by['human-glb']).toBeUndefined();
  });
});

describe('longTaskSummary', () => {
  it('counts tasks overlapping the window, with total blocking time', () => {
    const tasks = [
      { tMs: 10, ms: 60 },
      { tMs: 200, ms: 300 },
      { tMs: 900, ms: 80 },
      { tMs: 2000, ms: 70 },
    ];
    expect(longTaskSummary(tasks, 0, 1000)).toEqual({
      count: 3,
      totalMs: 440,
      maxMs: 300,
      blockingMs: 10 + 250 + 30,
    });
    expect(longTaskSummary(tasks, 1000, 1500).count).toBe(0);
  });
});

describe('alignRequests', () => {
  it('puts CDP times on the probe clock (zero = the document request plus t0)', () => {
    const [r] = alignRequests([{ startMs: 5_000_120, finishedMs: 5_000_300 }], 5_000_000, 20);
    expect(r).toMatchObject({ startMs: 100, finishedMs: 280 });
    expect(alignRequests([{ startMs: 10, finishedMs: null }], 0, 0)[0].finishedMs).toBeNull();
  });
});

describe('contextsSince', () => {
  it('keeps the entered page’s contexts and renumbers their losses', () => {
    const c = { list: [{ atMs: 10 }, { atMs: 500 }, { atMs: 900 }], lostIndex: [0, 2] };
    expect(contextsSince(c, 400)).toMatchObject({
      list: [{ atMs: 500 }, { atMs: 900 }],
      lostIndex: [1],
    });
    expect(contextsSince(c, 0)).toMatchObject({ lostIndex: [0, 2] });
  });
});

describe('entry limits', () => {
  it('apply by route prefix, the longest match winning', () => {
    const table = { '/t/demo/s/': { bufferMb: 1 }, '/t/': { bufferMb: 2 } };
    expect(entryLimitsFor('/t/demo/s/abc?apt=1', table)).toBe(table['/t/demo/s/']);
    expect(entryLimitsFor('/t/demo', table)).toBe(table['/t/']);
    expect(entryLimitsFor('/system', table)).toBeNull();
    expect(entryLimitsFor('/t/demo/s/abc')).toBe(ENTRY_LIMITS['/t/demo/s/']);
    // The care home's old links share its limits; a resident's view has its own, bare /resident none.
    expect(entryLimitsFor('/ward?room=resident-1')).toBe(ENTRY_LIMITS['/t/demo/s/']);
    expect(entryLimitsFor('/resident/resident-1?quality=low')).toBe(ENTRY_LIMITS['/resident/']);
    expect(entryLimitsFor('/resident')).toBeNull();
  });

  const entry = (over = {}) => ({
    readyMs: 3000,
    bufferMb: 60,
    longTasks: { count: 2, totalMs: 900, maxMs: 600, blockingMs: 800 },
    ...over,
  });
  const limits = { longestTaskMs: 1000, longTaskTotalMs: 2000, readyMs: 10000, bufferMb: 150 };
  it('pass inside the limits, and judge nothing without limits', () => {
    expect(entryVerdict(entry(), limits)).toEqual([]);
    expect(entryVerdict(entry({ readyMs: null }), null)).toEqual([]);
    // Only the limits given are judged.
    expect(entryVerdict(entry({ readyMs: null }), { bufferMb: 150 })).toEqual([]);
  });
  it('fail on the longest task, the total, a page that never got ready and the GL data', () => {
    const f = entryVerdict(
      entry({
        readyMs: null,
        bufferMb: 797.3,
        longTasks: { count: 9, totalMs: 5000, maxMs: 1200, blockingMs: 0 },
      }),
      limits,
    );
    expect(f).toHaveLength(4);
    expect(f[0]).toMatch(/longest main-thread task 1200 ms > 1000 ms/);
    expect(f[1]).toMatch(/long tasks total 5000 ms > 2000 ms \(9 task/);
    expect(f[2]).toMatch(/ready after never/);
    expect(f[3]).toMatch(/797\.3 MB of vertex\/index data uploaded before ready > 150 MB/);
  });
  it('fail on the textures uploaded and the main thread’s CPU time', () => {
    const f = entryVerdict(entry({ textureMpx: 89.4, cpuMs: 16000 }), {
      textureMpx: 60,
      cpuMs: 15000,
    });
    expect(f).toEqual([
      '[entry] 89.4 Mpx of textures uploaded before ready > 60 Mpx',
      '[entry] main-thread CPU 16000 ms before ready > 15000 ms',
    ]);
    expect(
      entryVerdict(entry({ textureMpx: 44.6, cpuMs: 8000 }), { textureMpx: 60, cpuMs: 15000 }),
    ).toEqual([]);
  });
});

describe('entryReport', () => {
  const base = {
    entry: {
      paints: { 'first-paint': 120, 'first-contentful-paint': 130 },
      lcpMs: 400,
      firstDrawMs: 900,
      pageReadyMs: 1500,
      sceneReadyMs: 2000,
    },
    longTasks: [{ tMs: 1000, ms: 400 }],
    requests: [
      {
        url: `${SITE}assets/a.js`,
        category: 'script',
        startMs: 5,
        finishedMs: 100,
        transferBytes: 10,
        decodedBytes: 40,
      },
      {
        url: `${SITE}humans/a.glb`,
        category: 'human-glb',
        startMs: 1200,
        finishedMs: 2500,
        transferBytes: 9,
        decodedBytes: 9,
      },
    ],
    m0: { ScriptDuration: 0, TaskDuration: 0 },
    m1: { ScriptDuration: 0.5, TaskDuration: 0.8, ThreadTime: 0.3, JSHeapUsedSize: 42e6 },
  };
  it('reports a page load from navigation start, network split at ready', () => {
    const e = entryReport({ ...base, startMs: 0, readyMs: 2000, settledMs: 9000 });
    expect(e).toMatchObject({
      from: 'load',
      fcpMs: 130,
      lcpMs: 400,
      firstDrawMs: 900,
      readyMs: 2000,
    });
    expect(e.scriptMs).toBeCloseTo(500);
    expect(e.cpuMs).toBeCloseTo(300);
    expect(e.heapMb).toBeCloseTo(42);
    expect(e.network.total.count).toBe(1);
    expect(e.networkSettled.total.count).toBe(2);
    expect(formatEntry(e)[0]).toMatch(/entry \(load\): fcp 130 ms/);
    expect(e.largest.map((r) => r.path)).toEqual(['/assets/a.js', '/humans/a.glb']);
  });
  it('reports an in-app entry from its click, without the page’s paints or earlier requests', () => {
    const e = entryReport({ ...base, startMs: 1000, readyMs: 2000, settledMs: 9000 });
    expect(e).toMatchObject({ from: 'navigation', fcpMs: null, firstDrawMs: -100, readyMs: 1000 });
    expect(e.networkSettled.total.count).toBe(1);
  });
});
