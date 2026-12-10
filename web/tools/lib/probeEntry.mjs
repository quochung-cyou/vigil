/**
 * Route entry for tools/perf_probe.mjs: what it costs to open a page, from
 * the navigation (a page load, or an in-app click with `--from`) until the
 * page says it is ready. Network totals come from the DevTools protocol
 * (every request, media range requests included), the paints, readiness and
 * long tasks from the in-page probe (probeInstrument.mjs).
 *
 * The pure parts (categories, sums, the verdict) are tested in
 * probeEntry.test.mjs; `recordNetwork` is the one piece that talks to CDP.
 */

/** What a request is, by its URL path (and MIME type for scripts and styles). */
export function requestCategory(url, mimeType = '') {
  let path = url;
  try {
    path = new URL(url).pathname;
  } catch {
    // Not a URL (data:, blob:): kept as given.
  }
  if (/^(data|blob):/.test(url)) return 'inline';
  if (/\/humans\/[^/]+\.glb$/.test(path)) return 'human-glb';
  if (/\.glb$/.test(path)) return 'glb';
  if (/\.(mp4|webm|m4v|mov)$/.test(path)) return 'video';
  if (/\/recordings\/[^/]+\.json(\.gz)?$/.test(path)) return 'recording';
  if (/\/renders\/.+\.json$/.test(path)) return 'render-json';
  if (/\.json(\.gz)?$/.test(path)) return 'json';
  if (/\.(m?js)$/.test(path) || /javascript/.test(mimeType)) return 'script';
  if (/\.css$/.test(path) || /text\/css/.test(mimeType)) return 'style';
  if (/\.(woff2?|ttf|otf)$/.test(path)) return 'font';
  if (/\.(png|jpe?g|webp|avif|svg|gif|ktx2|hdr|exr)$/.test(path)) return 'image';
  if (/text\/html/.test(mimeType) || path.endsWith('/')) return 'document';
  return 'other';
}

/**
 * Network totals of finished requests, per category and overall:
 * `{ count, transferBytes, decodedBytes }`. `transferBytes` is what came over
 * the wire (headers and compression included; 0 for a memory-cache hit),
 * `decodedBytes` the body after content decoding. Requests that finished
 * after `untilMs` (probe clock) are left out when it is given.
 */
export function networkSummary(requests, { untilMs = Infinity } = {}) {
  const by = {};
  const total = { count: 0, transferBytes: 0, decodedBytes: 0 };
  for (const r of requests) {
    if (r.finishedMs === null || r.finishedMs === undefined || r.finishedMs > untilMs) continue;
    if (r.failed) continue;
    const c = (by[r.category] ??= { count: 0, transferBytes: 0, decodedBytes: 0 });
    for (const acc of [c, total]) {
      acc.count += 1;
      acc.transferBytes += r.transferBytes;
      acc.decodedBytes += r.decodedBytes;
    }
  }
  return { total, by };
}

/**
 * Long tasks between `startMs` and `endMs`: count, total and longest, and the
 * total blocking time (each task's time past 50 ms, the part that delays input).
 */
export function longTaskSummary(longTasks, startMs, endMs) {
  const own = longTasks.filter((t) => t.tMs + t.ms > startMs && t.tMs < endMs);
  return {
    count: own.length,
    totalMs: own.reduce((s, t) => s + t.ms, 0),
    maxMs: own.reduce((m, t) => Math.max(m, t.ms), 0),
    blockingMs: own.reduce((s, t) => s + Math.max(0, t.ms - 50), 0),
  };
}

/**
 * The entry report from the in-page marks (`dump.entry`, probe clock), the
 * long tasks, the network log and two CDP metric snapshots (at the start of
 * the entry and when it was ready). `startMs` is the navigation: 0 for a page
 * load, the hash change for an in-app one.
 */
export function entryReport({
  entry,
  longTasks,
  requests,
  startMs,
  readyMs,
  m0,
  m1,
  settledMs,
  bufferBytes = 0,
  textureUploads = 0,
  texturePixels = 0,
}) {
  const rel = (t) => (t === null || t === undefined ? null : t - startMs);
  const fromLoad = startMs === 0;
  return {
    from: fromLoad ? 'load' : 'navigation',
    // Paints are per document: an in-app navigation has none of its own.
    firstPaintMs: fromLoad ? rel(entry.paints['first-paint']) : null,
    fcpMs: fromLoad ? rel(entry.paints['first-contentful-paint']) : null,
    lcpMs: fromLoad ? rel(entry.lcpMs) : null,
    firstDrawMs: rel(entry.firstDrawMs),
    pageReadyMs: rel(entry.pageReadyMs),
    sceneReadyMs: rel(entry.sceneReadyMs),
    readyMs: rel(readyMs),
    longTasks: longTaskSummary(longTasks, startMs, readyMs),
    scriptMs: (m1.ScriptDuration - m0.ScriptDuration) * 1000,
    // CPU time the page's main thread used (ThreadTime): unlike the wall-clock times above it
    // does not grow when other processes share the machine.
    cpuMs: ((m1.ThreadTime ?? 0) - (m0.ThreadTime ?? 0)) * 1000,
    taskMs: (m1.TaskDuration - m0.TaskDuration) * 1000,
    heapMb: m1.JSHeapUsedSize / 1e6,
    // Vertex and index data handed to WebGL until ready (bufferData), MB.
    bufferMb: bufferBytes / 1e6,
    // Texture uploads until ready (texImage2D, texSubImage2D): calls and megapixels written.
    textureUploads,
    textureMpx: texturePixels / 1e6,
    network: networkSummary(
      requests.filter((r) => r.startMs >= startMs),
      { untilMs: readyMs },
    ),
    // Everything the page fetched by the end of the settle phase (lazy loads after ready too).
    networkSettled: networkSummary(
      requests.filter((r) => r.startMs >= startMs),
      { untilMs: settledMs },
    ),
    largest: largestRequests(requests.filter((r) => r.startMs >= startMs)),
  };
}

/** The `limit` largest finished requests by decoded size, path only, for the report. */
export function largestRequests(requests, limit = 25) {
  const path = (url) => {
    try {
      return new URL(url).pathname;
    } catch {
      return url.slice(0, 60);
    }
  };
  return requests
    .filter((r) => r.finishedMs !== null && r.finishedMs !== undefined && !r.failed)
    .sort((a, b) => b.decodedBytes - a.decodedBytes)
    .slice(0, limit)
    .map((r) => ({
      path: path(r.url),
      category: r.category,
      transferBytes: r.transferBytes,
      decodedBytes: r.decodedBytes,
      startMs: Math.round(r.startMs),
      finishedMs: Math.round(r.finishedMs),
    }));
}

/**
 * The probe's context log (`{ list: [{ atMs }], lostIndex }`) restricted to
 * contexts made at or after `startMs`, indices renumbered: an entry from
 * another page (`--from`) is judged on the entered page's canvases only.
 */
export function contextsSince(contexts, startMs) {
  const list = contexts.list ?? [];
  const keep = list.map((c, i) => [c, i]).filter(([c]) => c.atMs >= startMs);
  const renumber = new Map(keep.map(([, i], j) => [i, j]));
  return {
    ...contexts,
    list: keep.map(([c]) => c),
    lostIndex: (contexts.lostIndex ?? [])
      .filter((i) => renumber.has(i))
      .map((i) => renumber.get(i)),
  };
}

/**
 * Entry limits [D] for `--check`, per route prefix (the longest match wins);
 * each is optional.
 *  - `bufferMb`, `textureMpx`: vertex/index data and texture pixels handed to
 *    WebGL until ready. Counts, not times: they hold on any machine. They
 *    caught the skeleton overlay's 3 M dots a figure (care home 797 MB of
 *    vertex data, 67 MB fixed) and the humans' duplicate images (89.4 Mpx,
 *    44.6 Mpx shared).
 *  - `cpuMs`: the main thread's CPU time until ready (CDP ThreadTime), which
 *    does not grow with other load on the machine (wall times do).
 *  - `longestTaskMs`, `longTaskTotalMs`, `readyMs`: wall-clock. On this host's
 *    software renderer (SwiftShader) shader compiles and uploads run on the
 *    CPU, so a GPU only gets faster.
 * Measured 2026-11-13 at 0c1e3b1 with the shared textures (SwiftShader,
 * ?quality=low, load average 130-170): care home 63 MB, 44.6 Mpx, CPU 7.4 s,
 * longest 7.0 s (6.9-8.6 s over runs); resident 6.2 MB, 25.5 Mpx, CPU 2.1 s,
 * longest 2.0 s. The limits leave about 2x (the skeleton bug was 29-41 s).
 */
const CARE_HOME = { bufferMb: 150, textureMpx: 60, cpuMs: 15000, longestTaskMs: 20000 };
export const ENTRY_LIMITS = {
  '/t/demo/s/': CARE_HOME,
  // The old links that open the care home (docs/SITE_MAP.md).
  '/ward': CARE_HOME,
  '/wing': CARE_HOME,
  // A resident's view (not bare /resident, which opens the care home).
  '/resident/': { bufferMb: 30, textureMpx: 40, cpuMs: 5000, longestTaskMs: 8000 },
};

/** The limits for `route`, or null when the route has none. */
export function entryLimitsFor(route, limits = ENTRY_LIMITS) {
  const path = route.split('?')[0];
  const keys = Object.keys(limits)
    .filter((k) => path === k || path.startsWith(k))
    .sort((a, b) => b.length - a.length);
  return keys.length ? limits[keys[0]] : null;
}

/** Human-readable failures of an entry report against `limits` (null: none judged). */
export function entryVerdict(entry, limits) {
  if (!limits) return [];
  const fail = [];
  const lt = entry.longTasks;
  const has = (k) => limits[k] !== undefined;
  if (has('longestTaskMs') && lt.maxMs > limits.longestTaskMs)
    fail.push(
      `[entry] longest main-thread task ${lt.maxMs.toFixed(0)} ms > ${limits.longestTaskMs} ms`,
    );
  if (has('longTaskTotalMs') && lt.totalMs > limits.longTaskTotalMs)
    fail.push(
      `[entry] long tasks total ${lt.totalMs.toFixed(0)} ms > ${limits.longTaskTotalMs} ms (${lt.count} task(s))`,
    );
  if (has('readyMs') && (entry.readyMs === null || entry.readyMs > limits.readyMs))
    fail.push(
      `[entry] ready after ${entry.readyMs === null ? 'never' : `${entry.readyMs.toFixed(0)} ms`} > ${limits.readyMs} ms`,
    );
  if (has('bufferMb') && (entry.bufferMb ?? 0) > limits.bufferMb)
    fail.push(
      `[entry] ${entry.bufferMb.toFixed(1)} MB of vertex/index data uploaded before ready > ${limits.bufferMb} MB`,
    );
  if (has('textureMpx') && (entry.textureMpx ?? 0) > limits.textureMpx)
    fail.push(
      `[entry] ${entry.textureMpx.toFixed(1)} Mpx of textures uploaded before ready > ${limits.textureMpx} Mpx`,
    );
  if (has('cpuMs') && (entry.cpuMs ?? 0) > limits.cpuMs)
    fail.push(
      `[entry] main-thread CPU ${entry.cpuMs.toFixed(0)} ms before ready > ${limits.cpuMs} ms`,
    );
  return fail;
}

const mb = (b) => (b / 1e6).toFixed(b < 1e7 ? 2 : 1);
const ms = (t) => (t === null || t === undefined ? '-' : t.toFixed(0));

/** Plain-text lines of an entry report, for the probe's console output. */
export function formatEntry(e) {
  const n = e.network;
  const s = e.networkSettled;
  const cats = Object.entries(s.by)
    .sort((a, b) => b[1].decodedBytes - a[1].decodedBytes)
    .map(([k, v]) => `${k} ${v.count}× ${mb(v.transferBytes)}/${mb(v.decodedBytes)}`);
  return [
    `entry (${e.from}): fcp ${ms(e.fcpMs)} ms, lcp ${ms(e.lcpMs)} ms, first draw ${ms(e.firstDrawMs)} ms, ready ${ms(e.readyMs)} ms`,
    `  long tasks to ready: ${e.longTasks.count}, total ${ms(e.longTasks.totalMs)} ms, longest ${ms(e.longTasks.maxMs)} ms, blocking ${ms(e.longTasks.blockingMs)} ms; script ${ms(e.scriptMs)} ms, tasks ${ms(e.taskMs)} ms, main-thread CPU ${ms(e.cpuMs)} ms; heap ${e.heapMb.toFixed(0)} MB, GL buffers ${e.bufferMb.toFixed(1)} MB, texture uploads ${e.textureUploads ?? 0} (${(e.textureMpx ?? 0).toFixed(1)} Mpx)`,
    `  network to ready: ${n.total.count} requests, ${mb(n.total.transferBytes)} MB over the wire, ${mb(n.total.decodedBytes)} MB decoded`,
    `  network after settle (MB wire/decoded): ${cats.join(', ')}`,
  ];
}

/**
 * Requests on the probe clock. CDP times its events on the browser's
 * monotonic clock; the page's clock starts at its navigation, which is when
 * the document request was sent (`documentMs`, CDP ms), and the probe's clock
 * `probeT0Ms` after that (probeInstrument's t0).
 */
export function alignRequests(requests, documentMs, probeT0Ms) {
  const shift = (t) => (t === null ? null : t - documentMs - probeT0Ms);
  return requests.map((r) => ({
    ...r,
    startMs: shift(r.startMs),
    finishedMs: shift(r.finishedMs),
  }));
}

/**
 * Record every request of a page through CDP's Network domain. Returns
 * `{ requests, documentMs, stop }`; each request is `{ url, category,
 * startMs, finishedMs, transferBytes, decodedBytes, failed, fromCache }`,
 * times in CDP ms (put them on the probe clock with alignRequests).
 * `documentMs()` is when the first document request was sent.
 */
export async function recordNetwork(cdp) {
  const byId = new Map();
  const requests = [];
  let documentMs = null;
  const on = {
    'Network.requestWillBeSent': (e) => {
      if (documentMs === null && e.type === 'Document') documentMs = e.timestamp * 1000;
      const r = {
        url: e.request.url,
        category: requestCategory(e.request.url),
        startMs: e.timestamp * 1000,
        finishedMs: null,
        transferBytes: 0,
        decodedBytes: 0,
        failed: false,
        fromCache: false,
      };
      byId.set(e.requestId, r);
      requests.push(r);
    },
    'Network.responseReceived': (e) => {
      const r = byId.get(e.requestId);
      if (!r) return;
      r.category = requestCategory(r.url, e.response.mimeType);
      r.fromCache = Boolean(e.response.fromDiskCache || e.response.fromPrefetchCache);
    },
    'Network.dataReceived': (e) => {
      const r = byId.get(e.requestId);
      if (r) r.decodedBytes += e.dataLength;
    },
    'Network.loadingFinished': (e) => {
      const r = byId.get(e.requestId);
      if (!r) return;
      r.finishedMs = e.timestamp * 1000;
      r.transferBytes = e.encodedDataLength;
    },
    'Network.loadingFailed': (e) => {
      const r = byId.get(e.requestId);
      if (!r) return;
      r.finishedMs = e.timestamp * 1000;
      r.failed = !e.canceled;
    },
  };
  for (const [name, f] of Object.entries(on)) cdp.on(name, f);
  await cdp.send('Network.enable');
  return {
    requests,
    documentMs: () => documentMs,
    stop: () => {
      for (const [name, f] of Object.entries(on)) cdp.off(name, f);
    },
  };
}
