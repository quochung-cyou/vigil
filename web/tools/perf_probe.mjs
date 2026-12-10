#!/usr/bin/env node
/**
 * Smoothness probe for the 3D twin: plays a scripted viewing session in
 * headless Chromium (SwiftShader, software WebGL, unless --gl names a GPU
 * mode) and measures what a viewer would feel. Build first (`npm run build`),
 * or use `npm run probe`.
 *
 * GPU timings need `--gl gpu-vulkan`, and only in the shared GPU's idle
 * windows (tools/optics/gpu_window.py's rule: no process on the GPU and
 * utilisation at most 5 % for two polls 60 s apart): the user's compute jobs
 * hold it, and GPU Chrome beside them is torn down (Xid 109). Under the default
 * SwiftShader the frame-pacing, steady long-task and interactive-stall limits are
 * not judged (a software renderer); WebGL object leaks, context loss, canvas
 * remounts, blank frames and the entry limits are.
 *
 *   node tools/perf_probe.mjs                     full session, report
 *   node tools/perf_probe.mjs --check             exit 1 if any limit fails (regression test)
 *   node tools/perf_probe.mjs --gl gpu-vulkan     the same on the GPU (idle windows only, above)
 *   node tools/perf_probe.mjs --gpu-info          print the WebGL renderer of each GL mode (starts
 *                                                 GPU Chrome: idle windows only)
 *   node tools/perf_probe.mjs --scenario quick --scale 0.5
 *   node tools/perf_probe.mjs --cpu-throttle 4 --dpr 2   a slower laptop with a HiDPI screen
 *   node tools/perf_probe.mjs --dev --profile --route /ward   who spends the main thread (CPU profile)
 *   node tools/perf_probe.mjs --scenario entry --route /t/demo/s/<site> --profile
 *                                                 what opening a page costs, and who spends it
 *   node tools/perf_probe.mjs --scenario entry --from /system --route /t/demo/s/<site>
 *                                                 the same entered by a click from another page
 *   node tools/perf_probe.mjs --url https://vigil-care-blue.vercel.app/ --scenario entry ...
 *                                                 a deployed site (its real transfer sizes)
 *
 * Per phase it reports frame pacing (rAF intervals), long tasks, React
 * commits per renderer, main-thread script time, WebGL objects created and
 * live, shader compiles, draws / triangles / passes per frame, canvas
 * resizes and remounts, context loss, and blank (near-black) frames found
 * in the compositor's own output. Limits: tools/lib/probeStats.mjs.
 * Frame-pacing limits are only judged on a hardware renderer.
 *
 * Every run also reports the route's entry (tools/lib/probeEntry.mjs): first
 * contentful paint, first WebGL draw and ready (entered: ready, no loader on
 * screen, the scene ready, for a second), the long tasks until then, script
 * time, JS heap, the vertex data handed to WebGL, and every request by kind
 * (bytes over the wire and decoded, GLBs, videos, recordings), until ready
 * and after the first phase. `--check` also holds routes to ENTRY_LIMITS
 * there. With `--profile`, the entry is profiled too (saved as
 * <route>.entry.cpuprofile; tools/cpuprofile_report.mjs reads it), a
 * production build's frames mapped to their sources through its source maps,
 * and the longest task's own share listed.
 */
import { mkdir, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { AUTO_ORDER, isSoftwareRenderer, launchBrowser, launchMode } from './lib/probeBrowser.mjs';
import { measureLuma, startCapture } from './lib/probeCapture.mjs';
import { dumpProbe, instrumentPage, rearmEntry, snapshotProbe } from './lib/probeInstrument.mjs';
import {
  alignRequests,
  contextsSince,
  entryLimitsFor,
  entryReport,
  entryVerdict,
  formatEntry,
  recordNetwork,
} from './lib/probeEntry.mjs';
import { buildResolver } from './lib/probeSourceMap.mjs';
import {
  loopMsForRoute,
  PLAY_LABELS,
  recordingDurationS,
  SCENARIOS,
  scenarioForRoute,
} from './lib/probeScenario.mjs';
import {
  blankRuns,
  DEFAULT_LIMITS,
  frameStats,
  growth,
  inWindow,
  median,
  sceneContexts,
  verdict,
} from './lib/probeStats.mjs';
import { startDev, startPreview } from './lib/previewServer.mjs';
import { reportName } from './lib/probePages.mjs';
import {
  appFrames,
  nearestAppTime,
  selfTimeBreakdown,
  sliceProfile,
  stackKey,
  topCounts,
  topSelfTime,
  topTotalTime,
} from './lib/probeTrace.mjs';
import { readSiteRecording } from './lib/siteRecording.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

const { values: args } = parseArgs({
  allowNegative: true,
  options: {
    check: { type: 'boolean', default: false },
    dev: { type: 'boolean', default: false },
    trace: { type: 'boolean', default: false },
    capture: { type: 'boolean', default: true },
    profile: { type: 'boolean', default: false },
    'gpu-info': { type: 'boolean', default: false },
    gl: { type: 'string', default: 'swiftshader' },
    route: { type: 'string', default: '/twin' },
    // Open this route first (or a comma list, each entered from the one before), then enter
    // --route by a click on its link (hovered first) or a hash change.
    from: { type: 'string' },
    // A deployed site instead of the local build (no server started).
    url: { type: 'string' },
    ready: { type: 'string', default: 'auto' },
    scenario: { type: 'string', default: 'auto' },
    dist: { type: 'string', default: 'dist' },
    scale: { type: 'string', default: '1' },
    'cpu-throttle': { type: 'string', default: '1' },
    dpr: { type: 'string', default: '1' },
    width: { type: 'string', default: '1600' },
    height: { type: 'string', default: '1000' },
    port: { type: 'string', default: '4378' },
    timeout: { type: 'string', default: '120000' },
    out: { type: 'string', default: 'screenshots/probe' },
  },
});

if (args['gpu-info']) {
  for (const mode of [...AUTO_ORDER]) {
    const r = await launchMode(mode).catch((e) => ({ error: e.message.split('\n')[0] }));
    if (r.browser) {
      console.log(
        `${mode.padEnd(12)} ${r.renderer ?? '(no WebGL2)'}${isSoftwareRenderer(r.renderer) ? '  [software]' : ''}`,
      );
      await r.browser.close();
    } else {
      console.log(`${mode.padEnd(12)} failed: ${r.error}`);
    }
  }
  process.exit(0);
}

const scenarioName = args.scenario === 'auto' ? scenarioForRoute(args.route) : args.scenario;
const makeScenario = SCENARIOS[scenarioName];
if (!makeScenario)
  throw new Error(
    `unknown --scenario ${scenarioName} (${Object.keys(SCENARIOS).join(', ')}, auto)`,
  );
// One loop of what the page plays (day clock, night recording, or nothing), in real time.
const recording = await readSiteRecording();
const loopMs = loopMsForRoute(args.route, recordingDurationS(recording));
const scenario = makeScenario(Number(args.scale), { loopMs, route: args.route });
const width = Number(args.width);
const height = Number(args.height);

async function cdpMetrics(cdp) {
  const { metrics } = await cdp.send('Performance.getMetrics');
  return Object.fromEntries(metrics.map((m) => [m.name, m.value]));
}

async function runStep(page, step) {
  if (step.seekFraction !== undefined) {
    const input = page.getByLabel('Playback position');
    const box = await input.boundingBox();
    if (!box) throw new Error('scrubber not visible');
    await input.click({ position: { x: step.seekFraction * box.width, y: box.height / 2 } });
  }
  const opt = step.optional === true;
  if (step.camera)
    await clickControl(
      page.getByRole('radio', { name: step.camera, exact: true }),
      step.camera,
      opt,
    );
  if (step.choose)
    await clickControl(
      page.getByRole('radio', { name: step.choose, exact: true }),
      step.choose,
      opt,
    );
  if (step.toggle)
    await clickControl(
      page.getByRole('button', { name: step.toggle, exact: true }),
      step.toggle,
      opt,
    );
  if (step.drag) {
    const x = width * 0.42;
    const y = height * 0.5;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + step.drag.dx, y + step.drag.dy, { steps: 30 });
    await page.mouse.up();
  }
  if (step.ensurePlaying) {
    for (const label of PLAY_LABELS) {
      const play = page.getByRole('button', { name: label, exact: true });
      if (await play.count()) await play.first().click();
    }
  }
  if (step.settleTier) await settleTier(page, step.settleTier);
  if (step.loseContext) {
    // The scene canvas is the one inside SceneCanvas's wrapper (data-quality).
    const lost = await page.evaluate(() => {
      const canvas = document.querySelector('[data-quality] canvas');
      const gl = canvas?.getContext('webgl2');
      const ext = gl?.getExtension('WEBGL_lose_context');
      if (!ext) return false;
      window.__probeLoseExt = ext;
      ext.loseContext();
      return true;
    });
    if (!lost) throw new Error('could not lose the scene context (no WEBGL_lose_context)');
    forcedLosses += 1;
    await page.waitForTimeout(step.loseContext.holdMs);
    // The app may already have replaced the canvas (its recovery); restoring the old one is then moot.
    await page.evaluate(() => {
      try {
        window.__probeLoseExt.restoreContext();
      } catch {
        // The lost canvas was discarded.
      }
    });
  }
  if (step.wait) await page.waitForTimeout(step.wait);
}

/**
 * `--ready auto`: the page has rendered (page-ready, or the scene itself on
 * full-bleed pages), and if it holds a 3D scene, that scene is ready too.
 * Any other value is a selector to wait for.
 */
async function waitReady(page) {
  const timeout = Number(args.timeout);
  if (args.ready !== 'auto') {
    await page.waitForSelector(args.ready, { timeout });
    return;
  }
  await page.waitForSelector('[data-scene-ready="true"], [data-page-ready="true"]', { timeout });
  if (await page.locator('[data-quality]').count()) {
    await page.waitForSelector('[data-scene-ready="true"]', { timeout });
  }
}

/**
 * Until the page is entered (probeInstrument's `entry.readyMs`): it said it
 * is ready, no loader is on screen, and its 3D scene, if any, is ready. After
 * an in-app navigation the marks are the entered page's own (rearmEntry
 * cleared them), so the page it came from never counts.
 */
async function waitEntryReady(page) {
  await page.waitForFunction(() => window.__probe.entry.readyMs !== null, null, {
    timeout: Number(args.timeout),
    polling: 100,
  });
}

/**
 * Enter `route` from the page on screen as a viewer does: hover its nav link,
 * then click it (a hover gives prefetching its real head start); without a
 * link, change the hash. Returns the probe-clock time of the click.
 */
async function enterByClick(page, route) {
  const link = page.locator(`a[href="#${route}"]`).first();
  if (await link.count()) {
    await link.hover();
    await page.waitForTimeout(HOVER_BEFORE_CLICK_MS);
    const startMs = await page.evaluate(rearmEntry);
    await link.click();
    return startMs;
  }
  const startMs = await page.evaluate(rearmEntry);
  await page.evaluate((hash) => {
    window.location.hash = hash;
  }, `#${route}`);
  return startMs;
}

/** A viewer's pause between pointing at a link and clicking it, ms [D]. */
const HOVER_BEFORE_CLICK_MS = 250;

/** Poll the render tier until it has not changed for `quietMs` (or `maxMs` passed). */
async function settleTier(page, { quietMs, maxMs }) {
  const read = () =>
    page.evaluate(
      () => document.querySelector('[data-quality]')?.getAttribute('data-quality') ?? null,
    );
  const start = Date.now();
  let last = await read();
  let since = Date.now();
  while (Date.now() - since < quietMs && Date.now() - start < maxMs) {
    await page.waitForTimeout(250);
    const now = await read();
    if (now !== last) {
      last = now;
      since = Date.now();
    }
  }
}

/** Context losses the probe caused itself (excluded from the verdict). */
let forcedLosses = 0;

/** Scenario controls the page does not have (a failure, reported instead of a click timeout). */
const missingControls = [];

async function clickControl(locator, label, optional = false) {
  if (await locator.count()) await locator.first().click();
  else if (!optional && !missingControls.includes(label)) missingControls.push(label);
}

function perSecond(counts, ms) {
  return Object.fromEntries(
    Object.entries(counts).map(([k, v]) => [k, (v * 1000) / Math.max(1, ms)]),
  );
}

/** Captures of one phase as `{ tMs, luma }` on the probe clock. */
function phaseCaptures(captures, name, offsetMs) {
  return captures
    .filter((c) => c.phase === name)
    .map((c) => ({ tMs: c.wallMs + offsetMs, luma: c.luma }));
}

/**
 * `referenceLuma`: how bright the scene normally is (median of the first
 * steady phase), so a phase that stays dark throughout is still caught.
 */
function summarise(r, dump, captures, offsetMs, referenceLuma) {
  const startMs = r.before.tMs;
  const endMs = r.after.tMs;
  const spanMs = endMs - startMs;
  const nFrames = Math.max(1, r.after.frames - r.before.frames);
  const long = inWindow(dump.longTasks, startMs, endMs, (x) => x.tMs);
  const caps = phaseCaptures(captures, r.phase.name, offsetMs);
  const { name, steady, allocFree, leakCheck, expectBlank, pacing } = r.phase;
  return {
    name,
    steady,
    allocFree,
    leakCheck,
    expectBlank,
    pacing,
    quality: r.after.quality,
    qualityFrom: r.before.quality,
    spanS: spanMs / 1000,
    frames: frameStats(inWindow(dump.frames, startMs, endMs)),
    longTasks: { count: long.length, maxMs: long.reduce((m, x) => Math.max(m, x.ms), 0) },
    scriptMsPerS: ((r.m1.ScriptDuration - r.m0.ScriptDuration) * 1e6) / Math.max(1, spanMs),
    commitsPerS: perSecond(growth(r.before.commits, r.after.commits), spanMs),
    gpu: {
      compiles: r.after.compiles - r.before.compiles,
      created: growth(r.before.created, r.after.created),
      liveGrowth: growth(r.before.live, r.after.live),
      live: r.after.live,
      drawsPerFrame: (r.after.draws - r.before.draws) / nFrames,
      trisPerFrame: (r.after.tris - r.before.tris) / nFrames,
      passesPerFrame: (r.after.binds - r.before.binds) / nFrames,
    },
    resizes: r.after.resizes - r.before.resizes,
    canvasesRemoved: r.after.canvasesRemoved - r.before.canvasesRemoved,
    heapMb: [r.before.heapMb, r.after.heapMb],
    captures: caps.length,
    blank: blankRuns(caps, { reference: referenceLuma }),
  };
}

function printTable(phases) {
  const rows = phases.map((p) => [
    p.name,
    p.frames.fps.toFixed(0),
    p.frames.p50Ms.toFixed(1),
    p.frames.p95Ms.toFixed(1),
    p.frames.p99Ms.toFixed(1),
    p.frames.maxMs.toFixed(0),
    String(p.frames.severe),
    String(p.longTasks.count),
    p.scriptMsPerS.toFixed(0),
    (p.commitsPerS['react-dom'] ?? 0).toFixed(0),
    (p.commitsPerS['@react-three/fiber'] ?? 0).toFixed(0),
    String(p.gpu.compiles),
    `${p.gpu.created.texture}/${p.gpu.created.buffer}/${p.gpu.created.framebuffer}`,
    `${p.gpu.liveGrowth.texture}/${p.gpu.liveGrowth.buffer}`,
    p.gpu.drawsPerFrame.toFixed(0),
    `${(p.gpu.trisPerFrame / 1000).toFixed(0)}k`,
    p.gpu.passesPerFrame.toFixed(0),
    String(p.resizes),
    `${p.blank.runs.length}/${p.captures}`,
    p.qualityFrom === p.quality ? String(p.quality) : `${p.qualityFrom}>${p.quality}`,
  ]);
  const head = [
    'phase',
    'fps',
    'p50',
    'p95',
    'p99',
    'max',
    '>100',
    'long',
    'js/s',
    'dom/s',
    'r3f/s',
    'compile',
    'new t/b/fb',
    'live Δt/b',
    'draw',
    'tris',
    'pass',
    'resize',
    'blank',
    'tier',
  ];
  const all = [head, ...rows];
  const w = head.map((_, i) => Math.max(...all.map((r) => r[i].length)));
  for (const r of all)
    console.log(r.map((c, i) => (i === 0 ? c.padEnd(w[i]) : c.padStart(w[i]))).join('  '));
}

const outDir = resolve(root, args.out);
await mkdir(outDir, { recursive: true });
const server = args.url
  ? { url: args.url.endsWith('/') ? args.url : `${args.url}/`, close: async () => {} }
  : args.dev
    ? await startDev(root, Number(args.port))
    : await startPreview(root, Number(args.port), args.dist);
const { browser, mode, renderer } = await launchBrowser(args.gl);
const software = isSoftwareRenderer(renderer);

/** rAF pacing of an empty page: what this browser's frame clock delivers with no work. */
async function harnessClock() {
  const page = await browser.newPage();
  try {
    await page.setContent('<html><body style="margin:0;background:#000"></body></html>');
    const ts = await page.evaluate(
      () =>
        new Promise((done) => {
          const out = [];
          const f = (t) => {
            out.push(t);
            if (out.length < 241) requestAnimationFrame(f);
            else done(out);
          };
          requestAnimationFrame(f);
        }),
    );
    return frameStats(ts);
  } finally {
    await page.close();
  }
}
const harness = await harnessClock();
console.log(
  `harness frame clock (empty page): ${harness.fps.toFixed(0)} fps, p50 ${harness.p50Ms.toFixed(1)} ms, p95 ${harness.p95Ms.toFixed(1)} ms`,
);
console.log(
  `perf_probe: ${args.route} on ${mode} (${renderer ?? 'no WebGL2'}), ${width}×${height} @${args.dpr}x, cpu ÷${args['cpu-throttle']}`,
);

let failures;
try {
  const context = await browser.newContext({
    viewport: { width, height },
    deviceScaleFactor: Number(args.dpr),
  });
  await context.addInitScript(instrumentPage, { trace: args.trace });
  const page = await context.newPage();
  const pageErrors = [];
  const consoleLines = new Map();
  page.on('pageerror', (e) => pageErrors.push(e.message));
  page.on('console', (m) => {
    if (m.type() === 'error' || m.type() === 'warning') {
      const key = `${m.type()}: ${m.text().slice(0, 160)}`;
      consoleLines.set(key, (consoleLines.get(key) ?? 0) + 1);
    }
  });
  const cdp = await context.newCDPSession(page);
  await cdp.send('Performance.enable');
  const throttle = Number(args['cpu-throttle']);
  if (throttle > 1) await cdp.send('Emulation.setCPUThrottlingRate', { rate: throttle });

  const network = await recordNetwork(cdp);
  const startProfile = async () => {
    await cdp.send('Profiler.enable');
    await cdp.send('Profiler.setSamplingInterval', { interval: 500 });
    await cdp.send('Profiler.start');
  };
  // The entry: a page load of --route, or (--from) a click into it from another page.
  let entryStartMs = 0;
  let em0;
  // The GL counters at the entry's start: a click entry counts only what the entered page uploads.
  const glCounters = () =>
    page.evaluate(() => ({
      bufferBytes: window.__probe.bufferBytes,
      textureUploads: window.__probe.textureUploads,
      texturePixels: window.__probe.texturePixels,
    }));
  let gl0 = { bufferBytes: 0, textureUploads: 0, texturePixels: 0 };
  if (args.from) {
    // A path through the site: the first page loaded, each next one entered by a click.
    const [first, ...then] = args.from.split(',').filter(Boolean);
    await page.goto(`${server.url}#${first}`, { waitUntil: 'load' });
    await waitReady(page);
    for (const route of then) {
      await page.waitForTimeout(1000);
      await enterByClick(page, route);
      await waitEntryReady(page);
    }
    await page.waitForTimeout(1000);
    if (args.profile) await startProfile();
    em0 = await cdpMetrics(cdp);
    gl0 = await glCounters();
    entryStartMs = await enterByClick(page, args.route);
    await waitEntryReady(page);
  } else {
    em0 = { ScriptDuration: 0, TaskDuration: 0, ThreadTime: 0 };
    if (args.profile) await startProfile();
    await page.goto(`${server.url}#${args.route}`, { waitUntil: 'load' });
    await waitReady(page);
    await waitEntryReady(page);
  }
  const em1 = await cdpMetrics(cdp);
  const entryProfile = args.profile ? (await cdp.send('Profiler.stop')).profile : null;
  const entryReadyMs = await page.evaluate(() => window.__probe.entry.readyMs);
  const glNow = await glCounters();
  const entryGl = {
    bufferBytes: glNow.bufferBytes - gl0.bufferBytes,
    textureUploads: glNow.textureUploads - gl0.textureUploads,
    texturePixels: glNow.texturePixels - gl0.texturePixels,
  };

  // A page without a 3D scene (Perception's charts) draws nothing: its entry is not a blank scene.
  if (scenarioName === 'entry' && (await page.locator('[data-quality]').count()) === 0)
    for (const phase of scenario) phase.expectBlank = true;
  let phaseName = 'load';
  const capture = args.capture
    ? await startCapture(cdp, () => phaseName)
    : { captures: [], stop: async () => {} };
  const offsetMs = (await page.evaluate(() => window.__probeNow())) - Date.now();
  const results = [];
  for (const phase of scenario) {
    phaseName = phase.name;
    const before = await page.evaluate(snapshotProbe);
    const m0 = await cdpMetrics(cdp);
    const profiling = args.profile && phase.steady;
    if (profiling) {
      await cdp.send('Profiler.enable');
      await cdp.send('Profiler.setSamplingInterval', { interval: 500 });
      await cdp.send('Profiler.start');
    }
    for (const step of phase.steps) await runStep(page, step);
    const hot = profiling ? topSelfTime((await cdp.send('Profiler.stop')).profile, 12) : null;
    const after = await page.evaluate(snapshotProbe);
    const m1 = await cdpMetrics(cdp);
    results.push({ phase, before, after, m0, m1, hot });
  }
  phaseName = 'done';
  const settledMs = await page.evaluate(() => window.__probeNow());
  await capture.stop();
  const dump = await page.evaluate(dumpProbe);
  await measureLuma(browser, capture.captures);
  network.stop();
  const probeT0 = await page.evaluate(() => window.__probeT0);
  const requests = alignRequests(network.requests, network.documentMs() ?? 0, probeT0);
  const entry = entryReport({
    entry: dump.entry,
    longTasks: dump.longTasks,
    requests,
    startMs: entryStartMs,
    readyMs: entryReadyMs,
    m0: em0,
    m1: em1,
    settledMs,
    ...entryGl,
  });

  const firstSteady = scenario.find((p) => p.steady)?.name;
  const steadyLumas = phaseCaptures(capture.captures, firstSteady, offsetMs).map((c) => c.luma);
  const referenceLuma = steadyLumas.length ? median(steadyLumas) : undefined;
  const phases = results.map((r) => summarise(r, dump, capture.captures, offsetMs, referenceLuma));
  const report = {
    route: args.route,
    mode,
    renderer,
    software,
    viewport: { width, height, dpr: Number(args.dpr) },
    cpuThrottle: throttle,
    harness,
    from: args.from ?? null,
    url: args.url ?? null,
    entry,
    // With --from, the page it came from had its own canvas: only the entered page's count.
    contexts: {
      ...sceneContexts(contextsSince(dump.contexts, entryStartMs)),
      forced: forcedLosses,
    },
    referenceLuma,
    contextDetail: dump.contexts,
    pageErrors,
    missingControls,
    console: Object.fromEntries(consoleLines),
    resizes: dump.resizes,
    compileAtMs: dump.compileAtMs,
    canvasRemovedAtMs: dump.canvasRemovedAtMs,
    phases,
  };
  const limits = software
    ? {
        ...DEFAULT_LIMITS,
        steadyP95Ms: Infinity,
        steadyP99Ms: Infinity,
        steadySevere: Infinity,
        steadyLongTasks: Infinity,
        interactiveSevere: Infinity,
        interactiveMaxMs: Infinity,
      }
    : DEFAULT_LIMITS;
  failures = [...verdict(report, limits), ...entryVerdict(entry, entryLimitsFor(args.route))];
  report.failures = failures;

  // Evidence: the darkest capture of each phase, and every blank capture.
  for (const p of phases) {
    const own = capture.captures.filter((c) => c.phase === p.name);
    if (own.length === 0) continue;
    const darkest = own.reduce((a, b) => (b.luma < a.luma ? b : a));
    await writeFile(join(outDir, `darkest_${p.name}.jpg`), Buffer.from(darkest.data, 'base64'));
  }
  if (entryProfile) {
    // A production build's frames named by its source maps (a deployed site has none).
    const maps = args.url || args.dev ? null : await buildResolver(resolve(root, args.dist));
    const isApp = (key) => key.includes(' src/');
    await maps?.load(entryProfile.nodes.map((n) => n.callFrame.url).filter(Boolean));
    entry.profile = {
      byKindMs: selfTimeBreakdown(entryProfile, maps?.resolve),
      self: topSelfTime(entryProfile, 16, maps?.resolve),
      total: topTotalTime(entryProfile, 24, maps?.resolve, isApp),
      nearest: nearestAppTime(entryProfile, 16, maps?.resolve, isApp),
    };
    // What the longest task of the entry ran: its window on the profile's clock (the
    // browser's monotonic clock, as CDP's network times; the probe clock is shifted from it).
    const own = dump.longTasks.filter((t) => t.tMs >= entryStartMs && t.tMs < entryReadyMs);
    const longest = own.reduce((a, b) => (b.ms > (a?.ms ?? 0) ? b : a), null);
    if (longest && network.documentMs() !== null) {
      const fromUs = (longest.tMs + probeT0 + network.documentMs()) * 1000;
      const slice = sliceProfile(entryProfile, fromUs, fromUs + longest.ms * 1000);
      entry.profile.longestTask = {
        atMs: longest.tMs - entryStartMs,
        ms: longest.ms,
        byKindMs: selfTimeBreakdown(slice, maps?.resolve),
        nearest: nearestAppTime(slice, 12, maps?.resolve, isApp),
      };
    }
  }
  const name = reportName(args.route);
  await writeFile(join(outDir, `${name}.json`), `${JSON.stringify(report, null, 2)}\n`);
  // The raw entry profile: opens in Chrome DevTools (Performance > Load profile).
  if (entryProfile)
    await writeFile(join(outDir, `${name}.entry.cpuprofile`), JSON.stringify(entryProfile));

  printTable(phases);
  for (const line of formatEntry(entry)) console.log(line);
  if (entry.profile) {
    const row = (h) =>
      `      ${h.ms.toFixed(0).padStart(6)} ms  ${(h.share * 100).toFixed(1).padStart(5)}%  ${h.key}`;
    console.log(
      `  [entry] main-thread time by kind (ms): ${Object.entries(entry.profile.byKindMs)
        .map(([k, v]) => `${k} ${v.toFixed(0)}`)
        .join(', ')}${software ? ' (webgl: the software renderer doing the GPU work)' : ''}`,
    );
    console.log(`  [entry] main-thread self time (CPU profile):`);
    for (const h of entry.profile.self) console.log(row(h));
    console.log(`  [entry] app functions by total time (itself and what it called):`);
    for (const h of entry.profile.total) console.log(row(h));
    console.log(
      `  [entry] time charged to the nearest app function (library and native work included):`,
    );
    for (const h of entry.profile.nearest) console.log(row(h));
    const lt = entry.profile.longestTask;
    if (lt) {
      console.log(
        `  [entry] the longest task (${lt.ms.toFixed(0)} ms at ${lt.atMs.toFixed(0)} ms) by kind (ms): ${Object.entries(
          lt.byKindMs,
        )
          .map(([k, v]) => `${k} ${v.toFixed(0)}`)
          .join(', ')}; by nearest app function:`,
      );
      for (const h of lt.nearest) console.log(row(h));
    }
  }
  for (const r of results.filter((x) => x.hot)) {
    console.log(`  [${r.phase.name}] main-thread self time (CPU profile):`);
    for (const h of r.hot)
      console.log(
        `      ${h.ms.toFixed(0).padStart(6)} ms  ${(h.share * 100).toFixed(1).padStart(5)}%  ${h.key}`,
      );
  }
  for (const p of phases.filter((x) => x.leakCheck)) {
    console.log(`live growth over [${p.name}]: ${JSON.stringify(p.gpu.liveGrowth)}`);
  }
  console.log(`render tier by phase: ${phases.map((p) => `${p.name}=${p.quality}`).join(' ')}`);
  console.log(
    `contexts: ${dump.contexts.created} created, ${dump.contexts.lost} lost; canvas resizes: ${dump.resizes.length}; shader compiles: ${dump.compileAtMs.length}; page readPixels calls: ${results.at(-1)?.after.readPixels ?? 0}`,
  );
  for (const [line, n] of consoleLines) console.log(`  console ×${n} ${line}`);
  dump.contexts.list.forEach((c, i) => {
    const lost = dump.contexts.lostIndex.includes(i) ? ' LOST' : '';
    const where = appFrames(c.stack, 2).join(' <- ') || '(no app frame)';
    console.log(
      `  context ${i} at ${(c.atMs / 1000).toFixed(2)} s ${c.size.join('×')} ${c.inDocument ? 'in page' : 'detached'}${lost}: ${where}`,
    );
  });
  // Attribution: what compiled shaders and allocated buffers, per phase.
  for (const r of results) {
    const [a, b] = [r.before.tMs, r.after.tMs];
    const compiles = inWindow(dump.compileLog, a, b, (e) => e.tMs);
    if (compiles.length) {
      const names = topCounts(compiles, (e) => e.name, 6).map((x) => `${x.key} ×${x.count}`);
      console.log(`  [${r.phase.name}] compiles: ${names.join(', ')}`);
    }
    if (!args.trace) continue;
    for (const x of topCounts(compiles, (e) => stackKey(e), 4))
      console.log(`      compile ×${x.count} ${x.key}`);
    const signature = (e) =>
      (e.defines ?? [])
        .filter((d) => !/^(SHADER_|GAMMA|LINEAR|precision)/.test(d))
        .join(' ')
        .slice(0, 150);
    for (const x of topCounts(compiles, signature, 6)) {
      const recs = [
        ...new Set(
          compiles.filter((e) => signature(e) === x.key).map((e) => Math.round(e.rec ?? -1)),
        ),
      ];
      console.log(
        `      ×${x.count} at rec t ${recs.slice(0, 12).join(',')}: ${x.key || '(no defines)'}`,
      );
    }
    const traced = inWindow(dump.allocLog, a, b, (e) => e.tMs);
    for (const kind of ['framebuffer', 'texture', 'buffer']) {
      const own = traced.filter((e) => e.kind === kind);
      for (const x of topCounts(own, (e) => stackKey(e, 4), 3))
        console.log(`      ${kind} ×${x.count} ${x.key}`);
    }
    const allocs = traced.filter((e) => e.kind === 'buffer');
    const bins = topCounts(
      allocs,
      (e) => String(Math.floor((e.rec ?? -10) / 10) * 10).padStart(4),
      30,
    )
      .sort((p, q) => Number(p.key) - Number(q.key))
      .map((x) => `${x.key.trim()}s:${x.count}`);
    if (bins.length) console.log(`      buffers by rec t (10 s bins): ${bins.join(' ')}`);
  }
  if (!args.capture) console.log('note: capture off: blank frames not checked');
  if (software) console.log('note: software renderer: frame-pacing limits not judged');
  if (Number(args.scale) < 1) {
    console.log(
      'note: --scale < 1: the play phases are shorter than a loop, so leaks are not judged',
    );
  }
  console.log(failures.length ? `FAIL (${failures.length}):\n  ${failures.join('\n  ')}` : 'PASS');
  console.log(`report: ${join(outDir, `${name}.json`)}`);
} finally {
  await browser.close();
  await server.close();
}
if (args.check && failures?.length) process.exit(1);
