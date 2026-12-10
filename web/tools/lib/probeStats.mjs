/**
 * Statistics for tools/perf_probe.mjs: frame pacing, blank-frame runs,
 * GPU-object growth and the pass/fail verdict. Pure (no I/O) so it is
 * unit-tested in probeStats.test.mjs.
 */

/** Nearest-rank percentile of an ascending array; NaN when empty. */
export function percentile(sorted, p) {
  if (sorted.length === 0) return Number.NaN;
  const rank = Math.ceil((p / 100) * sorted.length);
  return sorted[Math.min(sorted.length - 1, Math.max(0, rank - 1))];
}

export function median(values) {
  return percentile(
    [...values].sort((a, b) => a - b),
    50,
  );
}

/** Values whose time (from `timeOf`) lies in [startMs, endMs). */
export function inWindow(values, startMs, endMs, timeOf = (v) => v) {
  return values.filter((v) => {
    const t = timeOf(v);
    return t >= startMs && t < endMs;
  });
}

/**
 * Frame pacing from requestAnimationFrame timestamps (ms): intervals,
 * percentiles, and hitches (intervals over `hitchMs`) and severe hitches
 * (over `severeMs`).
 */
export function frameStats(timestamps, { hitchMs = 50, severeMs = 100 } = {}) {
  const intervals = [];
  for (let i = 1; i < timestamps.length; i += 1) intervals.push(timestamps[i] - timestamps[i - 1]);
  const sorted = [...intervals].sort((a, b) => a - b);
  const spanMs = timestamps.length > 1 ? timestamps[timestamps.length - 1] - timestamps[0] : 0;
  return {
    frames: intervals.length,
    fps: spanMs > 0 ? (intervals.length * 1000) / spanMs : 0,
    p50Ms: percentile(sorted, 50),
    p95Ms: percentile(sorted, 95),
    p99Ms: percentile(sorted, 99),
    maxMs: sorted.length ? sorted[sorted.length - 1] : Number.NaN,
    hitches: intervals.filter((x) => x > hitchMs).length,
    severe: intervals.filter((x) => x > severeMs).length,
  };
}

/**
 * Runs of blank (near-black) frames among `{ tMs, luma }` captures (luma
 * 0-255). A frame is blank when its luma is below max(`floor`, `rel` × the
 * reference luma), i.e. it went dark relative to how the scene normally
 * looks. The reference is `reference` when given (a phase that is black
 * throughout must still fail), else the median of the captures given.
 */
export function blankRuns(captures, { rel = 0.3, floor = 6, reference } = {}) {
  if (captures.length === 0) return { medianLuma: Number.NaN, limit: floor, runs: [] };
  const medianLuma = reference ?? median(captures.map((c) => c.luma));
  const limit = Math.max(floor, rel * medianLuma);
  const runs = [];
  let run = null;
  for (const c of captures) {
    if (c.luma < limit) {
      if (!run) run = { startMs: c.tMs, endMs: c.tMs, frames: 0, minLuma: c.luma };
      run.endMs = c.tMs;
      run.frames += 1;
      run.minLuma = Math.min(run.minLuma, c.luma);
    } else if (run) {
      runs.push(run);
      run = null;
    }
  }
  if (run) runs.push(run);
  return { medianLuma, limit, runs };
}

/**
 * Per-key difference `after - before` of two count snapshots: live-object
 * growth, or what a cumulative counter added over a phase.
 */
export function growth(before, after) {
  const out = {};
  for (const key of Object.keys(after)) out[key] = after[key] - (before[key] ?? 0);
  return out;
}

/**
 * Split recorded WebGL contexts into the page's own scene canvases (attached
 * to the document) and detached helper contexts (e.g. a glyph generator's
 * off-screen canvas, which a library may create and discard). Only scene
 * contexts are visible; losing one is the black-screen failure.
 * `contexts` is the probe's `{ list: [{ inDocument }], lostIndex: [i] }`.
 */
export function sceneContexts(contexts) {
  const list = contexts.list ?? [];
  const lost = contexts.lostIndex ?? [];
  const scene = list.map((c, i) => [c, i]).filter(([c]) => c.inDocument);
  const helpers = list.map((c, i) => [c, i]).filter(([c]) => !c.inDocument);
  const lostOf = (pairs) => pairs.filter(([, i]) => lost.includes(i)).length;
  return {
    created: scene.length,
    lost: lostOf(scene),
    helpers: helpers.length,
    helpersLost: lostOf(helpers),
  };
}

/**
 * Default limits [D]. Steady playback must hold ~60 fps with no stall a
 * viewer would see (100 ms = 6 missed frames) and allocate nothing on the
 * GPU; every phase must stay non-blank, keep its WebGL context and its canvas.
 */
export const DEFAULT_LIMITS = {
  steadyP95Ms: 20,
  steadyP99Ms: 34,
  steadySevere: 0,
  steadyLongTasks: 0,
  interactiveSevere: 2,
  interactiveMaxMs: 250,
  leakTolerance: { texture: 2, buffer: 4, framebuffer: 1, renderbuffer: 1, program: 0 },
};

/**
 * Pass/fail for a probe report. `report.phases` is a list of
 * `{ name, steady, allocFree, leakCheck, expectBlank, pacing, frames,
 *    longTasks, gpu: { compiles, created, liveGrowth, drawsPerFrame }, blank,
 *    canvasesRemoved, resizes }` (flags: tools/lib/probeScenario.mjs);
 * `report.contexts` is the scene-canvas count from `sceneContexts` plus
 * `forced`, the losses the probe caused itself. Returns human-readable
 * failures (empty = pass).
 */
export function verdict(report, limits = DEFAULT_LIMITS) {
  const fail = [];
  const unforced = report.contexts.lost - (report.contexts.forced ?? 0);
  if (unforced > 0) {
    fail.push(`scene WebGL context lost ${unforced} time(s) (the 3D view goes black)`);
  }
  // A forced loss may be answered with one fresh canvas (and context).
  const allowedContexts = 1 + (report.contexts.forced ?? 0);
  if (report.contexts.created > allowedContexts) {
    fail.push(
      `${report.contexts.created} scene WebGL contexts created on one page (canvas remounted or a second canvas; ${allowedContexts} allowed)`,
    );
  }
  for (const e of report.pageErrors ?? []) fail.push(`page error: ${e}`);
  for (const c of report.missingControls ?? [])
    fail.push(`scenario control "${c}" not found on the page`);
  for (const p of report.phases) {
    const tag = `[${p.name}]`;
    if (!p.expectBlank && p.gpu.drawsPerFrame === 0) fail.push(`${tag} the scene drew nothing`);
    if (p.allocFree) {
      const made = Object.entries(p.gpu.created).filter(([, n]) => n > 0);
      if (made.length || p.gpu.compiles > 0) {
        const what = made
          .map(([k, n]) => `${n} ${k}(s)`)
          .concat(p.gpu.compiles ? [`${p.gpu.compiles} compile(s)`] : []);
        fail.push(`${tag} must only switch visibility, but created ${what.join(', ')}`);
      }
    }
    if (p.leakCheck) {
      for (const [kind, n] of Object.entries(p.gpu.liveGrowth)) {
        const tol = limits.leakTolerance[kind] ?? 0;
        if (n > tol)
          fail.push(`${tag} live ${kind}s grew by ${n} over a full loop (leak; tolerance ${tol})`);
      }
    }
    if (!p.expectBlank && p.blank.runs.length > 0) {
      const worst = p.blank.runs.reduce((a, b) => (b.frames > a.frames ? b : a));
      fail.push(
        `${tag} ${p.blank.runs.length} blank run(s); longest ${worst.frames} capture(s) at ${(worst.startMs / 1000).toFixed(1)} s (luma ${worst.minLuma.toFixed(0)} vs median ${p.blank.medianLuma.toFixed(0)})`,
      );
    }
    if (p.canvasesRemoved > 0 && !p.expectBlank)
      fail.push(`${tag} a canvas was removed ${p.canvasesRemoved} time(s) (scene unmounted)`);
    if (p.expectBlank || p.pacing === false) continue;
    if (p.steady) {
      if (p.qualityFrom && p.quality && p.qualityFrom !== p.quality) {
        fail.push(
          `${tag} render tier changed ${p.qualityFrom}>${p.quality} during steady playback (effects rebuilt mid-play)`,
        );
      }
      const f = p.frames;
      if (f.p95Ms > limits.steadyP95Ms)
        fail.push(`${tag} p95 frame ${f.p95Ms.toFixed(1)} ms > ${limits.steadyP95Ms} ms`);
      if (f.p99Ms > limits.steadyP99Ms)
        fail.push(`${tag} p99 frame ${f.p99Ms.toFixed(1)} ms > ${limits.steadyP99Ms} ms`);
      if (f.severe > limits.steadySevere)
        fail.push(`${tag} ${f.severe} stall(s) over 100 ms (max ${f.maxMs.toFixed(0)} ms)`);
      if (p.longTasks.count > limits.steadyLongTasks)
        fail.push(
          `${tag} ${p.longTasks.count} long task(s), max ${p.longTasks.maxMs.toFixed(0)} ms`,
        );
      if (p.gpu.compiles > 0)
        fail.push(`${tag} ${p.gpu.compiles} shader compile(s) during steady playback`);
      if (p.gpu.created.framebuffer > 0)
        fail.push(
          `${tag} ${p.gpu.created.framebuffer} framebuffer(s) created during steady playback`,
        );
      if (p.resizes > 0)
        fail.push(`${tag} canvas resized ${p.resizes} time(s) during steady playback`);
    } else {
      const f = p.frames;
      if (f.severe > limits.interactiveSevere) fail.push(`${tag} ${f.severe} stall(s) over 100 ms`);
      if (f.maxMs > limits.interactiveMaxMs)
        fail.push(`${tag} longest frame ${f.maxMs.toFixed(0)} ms > ${limits.interactiveMaxMs} ms`);
    }
  }
  return fail;
}
