/**
 * Multi-route summary for tools/probe_pages.mjs: one row per page from each
 * perf_probe report. Pure, tested in probePages.test.mjs.
 */

/** Every routed page with a 3D scene, the twin last (its session is the longest). */
export const PAGE_ROUTES = [
  '/',
  '/ward',
  '/resident',
  '/family',
  '/physics',
  '/system',
  '/hardware',
  '/twin',
];

/** File name perf_probe writes a route's report under ("/" is "home"). */
export function reportName(route) {
  return route.split('?')[0].replace(/\W+/g, '') || 'home';
}

const sum = (xs) => xs.reduce((a, b) => a + b, 0);

/** One summary row of a perf_probe report. */
export function summariseReport(route, report) {
  const steady = report.phases.filter((p) => p.steady);
  const leak = report.phases.filter((p) => p.leakCheck);
  const judged = report.phases.filter((p) => !p.expectBlank);
  const growthOf = (p) => sum(Object.values(p.gpu.liveGrowth).map((n) => Math.max(0, n)));
  return {
    route,
    failures: report.failures?.length ?? 0,
    steadyCompiles: sum(steady.map((p) => p.gpu.compiles)),
    steadyBuffers: sum(steady.map((p) => p.gpu.created.buffer ?? 0)),
    leakGrowth: sum(leak.map(growthOf)),
    blankRuns: sum(judged.map((p) => p.blank.runs.length)),
    longTasks: sum(steady.map((p) => p.longTasks.count)),
    maxFrameMs: Math.max(0, ...steady.map((p) => p.frames.maxMs).filter(Number.isFinite)),
    p95Ms: Math.max(0, ...steady.map((p) => p.frames.p95Ms).filter(Number.isFinite)),
    tier: report.phases.at(-1)?.quality ?? null,
  };
}

/** One entry row of a perf_probe report (its `entry`, tools/lib/probeEntry.mjs). */
export function summariseEntry(route, report) {
  const e = report.entry;
  const settled = e.networkSettled;
  const count = (k) => settled.by[k]?.count ?? 0;
  return {
    route,
    from: report.from ?? null,
    fcpMs: e.fcpMs,
    firstDrawMs: e.firstDrawMs,
    readyMs: e.readyMs,
    longTasks: e.longTasks.count,
    longTotalMs: e.longTasks.totalMs,
    longestMs: e.longTasks.maxMs,
    heapMb: e.heapMb,
    cpuMs: e.cpuMs ?? NaN,
    bufferMb: e.bufferMb ?? NaN,
    textureMpx: e.textureMpx ?? NaN,
    wireMb: settled.total.transferBytes / 1e6,
    decodedMb: settled.total.decodedBytes / 1e6,
    glbs: count('human-glb') + count('glb'),
    videos: count('video'),
    recordings: count('recording'),
    draws: report.phases.at(-1)?.gpu.drawsPerFrame ?? NaN,
    trisK: (report.phases.at(-1)?.gpu.trisPerFrame ?? NaN) / 1000,
    failures: report.failures?.length ?? 0,
  };
}

/** Plain-text table of entry rows. */
export function formatEntryTable(rows) {
  const ms = (x) => (x === null || x === undefined || Number.isNaN(x) ? '-' : x.toFixed(0));
  const head = [
    'route',
    'fcp',
    'draw1',
    'ready',
    'long',
    'long ms',
    'max ms',
    'cpu ms',
    'heap MB',
    'buf MB',
    'tex Mpx',
    'wire MB',
    'dec MB',
    'glb',
    'video',
    'rec',
    'draws',
    'tris k',
    'fail',
  ];
  const body = rows.map((r) => [
    r.from ? `${r.from} > ${r.route}` : r.route,
    ms(r.fcpMs),
    ms(r.firstDrawMs),
    ms(r.readyMs),
    String(r.longTasks),
    ms(r.longTotalMs),
    ms(r.longestMs),
    ms(r.cpuMs),
    ms(r.heapMb),
    ms(r.bufferMb),
    ms(r.textureMpx),
    r.wireMb.toFixed(1),
    r.decodedMb.toFixed(1),
    String(r.glbs),
    String(r.videos),
    String(r.recordings),
    ms(r.draws),
    ms(r.trisK),
    String(r.failures),
  ]);
  const all = [head, ...body];
  const w = head.map((_, i) => Math.max(...all.map((r) => r[i].length)));
  return all
    .map((r) => r.map((c, i) => (i === 0 ? c.padEnd(w[i]) : c.padStart(w[i]))).join('  '))
    .join('\n');
}

/** Plain-text table of summary rows. */
export function formatTable(rows) {
  const head = [
    'route',
    'fail',
    'compile',
    'buffers',
    'leak',
    'blank',
    'long',
    'max ms',
    'p95 ms',
    'tier',
  ];
  const body = rows.map((r) => [
    r.route,
    String(r.failures),
    String(r.steadyCompiles),
    String(r.steadyBuffers),
    String(r.leakGrowth),
    String(r.blankRuns),
    String(r.longTasks),
    r.maxFrameMs.toFixed(0),
    r.p95Ms.toFixed(1),
    String(r.tier),
  ]);
  const all = [head, ...body];
  const w = head.map((_, i) => Math.max(...all.map((r) => r[i].length)));
  return all
    .map((r) => r.map((c, i) => (i === 0 ? c.padEnd(w[i]) : c.padStart(w[i]))).join('  '))
    .join('\n');
}
