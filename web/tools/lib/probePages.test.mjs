import { describe, expect, it } from 'vitest';
import {
  formatEntryTable,
  formatTable,
  PAGE_ROUTES,
  reportName,
  summariseEntry,
  summariseReport,
} from './probePages.mjs';

function phase(name, extra = {}) {
  return {
    name,
    steady: true,
    quality: 'low',
    frames: { maxMs: 34, p95Ms: 17 },
    longTasks: { count: 0 },
    gpu: { compiles: 0, created: { buffer: 0 }, liveGrowth: { texture: 0, buffer: 0 } },
    blank: { runs: [] },
    ...extra,
  };
}

describe('reportName', () => {
  it('matches perf_probe file names', () => {
    expect(reportName('/')).toBe('home');
    expect(reportName('/ward')).toBe('ward');
    expect(reportName('/twin?quality=low')).toBe('twin');
  });
});

describe('PAGE_ROUTES', () => {
  it('lists each page once with the twin last', () => {
    expect(new Set(PAGE_ROUTES).size).toBe(PAGE_ROUTES.length);
    expect(PAGE_ROUTES.at(-1)).toBe('/twin');
    expect(PAGE_ROUTES).toContain('/');
  });
});

describe('summariseReport', () => {
  it('sums steady compiles and buffers, leak growth and judged blanks', () => {
    const report = {
      failures: ['x'],
      phases: [
        phase('warmup', {
          steady: false,
          gpu: { compiles: 9, created: { buffer: 50 }, liveGrowth: {} },
        }),
        phase('play-a', {
          gpu: { compiles: 1, created: { buffer: 3 }, liveGrowth: { buffer: 3 } },
        }),
        phase('play-b', {
          leakCheck: true,
          frames: { maxMs: 120, p95Ms: 33.4 },
          gpu: { compiles: 0, created: { buffer: 2 }, liveGrowth: { buffer: 2, texture: -1 } },
        }),
        phase('context-loss', { steady: false, expectBlank: true, blank: { runs: [{}] } }),
        phase('recovered', { steady: false, blank: { runs: [{}] } }),
      ],
    };
    expect(summariseReport('/ward', report)).toEqual({
      route: '/ward',
      failures: 1,
      steadyCompiles: 1,
      steadyBuffers: 5,
      leakGrowth: 2,
      blankRuns: 1,
      longTasks: 0,
      maxFrameMs: 120,
      p95Ms: 33.4,
      tier: 'low',
    });
  });
});

describe('formatTable', () => {
  it('prints a header and one aligned row per route', () => {
    const row = summariseReport('/', { failures: [], phases: [phase('play-a')] });
    const lines = formatTable([row]).split('\n');
    expect(lines).toHaveLength(2);
    expect(lines[0].startsWith('route')).toBe(true);
    expect(lines[1].startsWith('/')).toBe(true);
    expect(lines[0].length).toBe(lines[1].length);
  });
});

describe('summariseEntry', () => {
  const report = {
    from: '/system',
    failures: ['[entry] x'],
    phases: [phase('settle', { gpu: { drawsPerFrame: 400, trisPerFrame: 180000 } })],
    entry: {
      fcpMs: null,
      firstDrawMs: 900,
      readyMs: 4000,
      longTasks: { count: 3, totalMs: 2100, maxMs: 1500 },
      heapMb: 120,
      networkSettled: {
        total: { count: 9, transferBytes: 2e6, decodedBytes: 11e6 },
        by: {
          'human-glb': { count: 6, transferBytes: 1e6, decodedBytes: 1e6 },
          video: { count: 1, transferBytes: 1, decodedBytes: 1 },
          recording: { count: 2, transferBytes: 1, decodedBytes: 1 },
        },
      },
    },
  };
  it('reads the entry, its requests by kind and what a frame draws', () => {
    expect(summariseEntry('/t/demo/s/x', report)).toMatchObject({
      from: '/system',
      readyMs: 4000,
      longTotalMs: 2100,
      longestMs: 1500,
      wireMb: 2,
      decodedMb: 11,
      glbs: 6,
      videos: 1,
      recordings: 2,
      draws: 400,
      trisK: 180,
      failures: 1,
    });
  });
  it('prints aligned rows, the click path named', () => {
    const lines = formatEntryTable([summariseEntry('/t/demo/s/x', report)]).split('\n');
    expect(lines[1].startsWith('/system > /t/demo/s/x')).toBe(true);
    expect(lines[0].length).toBe(lines[1].length);
  });
});
