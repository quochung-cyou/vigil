#!/usr/bin/env node
/**
 * Checks that the Twin's camera panel shows the moment being played, from
 * the apartment's own episode clips. Build first (`npm run build`).
 *
 *   node tools/camera_check.mjs                       screenshots of apt-1's camera view, one in
 *                                                     the middle of each of its IR clips
 *   node tools/camera_check.mjs --apartment apt-3     another apartment's
 *   node tools/camera_check.mjs --times 150,190       other moments (outside every clip the panel
 *                                                     must show no video)
 *   node tools/camera_check.mjs --check               also play the longest IR clip at every
 *                                                     site speed the video follows (1×, 4×, 16×
 *                                                     today) and fail if the panel's video
 *                                                     drifts from the clock: p95 over videoSync's
 *                                                     re-seek tolerance plus half the scrubber
 *                                                     step (0.30, 0.30, 0.58 s at 10 fps), or
 *                                                     fewer than 20 samples in the clip
 *   node tools/camera_check.mjs --timeout 600000      software WebGL (SwiftShader, the default --gl:
 *                                                     no GPU), with the time it needs
 *   node tools/camera_check.mjs --gl gpu-vulkan       on the GPU: only through tools/optics/gpu_window.py,
 *                                                     in the shared GPU's idle windows (the user's compute
 *                                                     jobs hold it; GPU Chrome beside them is torn down)
 *   node tools/camera_check.mjs --viewport 480x300    a smaller page (default 1600x1000): fast enough
 *                                                     under SwiftShader for the playback clock to keep
 *                                                     real time, which the drift lines' advance shows
 *   node tools/camera_check.mjs --panel               also a 2× close-up of the panel's picture
 *                                                     (with the perception overlay) per moment
 *
 * Screenshots are paused at `t` in the "Camera" preset, so the 3D view and
 * the panel show the same room from the same point at the same moment. In a
 * clip, the panel's video must sit on the frame captured at t (video time
 * counts from the clip's start); outside every clip it must show none. The
 * apartment's stream (renders/stream/wing_night_<apartment>/stream.json,
 * vigil-stream/2) is required: without it the check fails.
 */
import { mkdir, readFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import {
  cameraShotUrl,
  clipAt,
  clipMoments,
  DEFAULT_VIEWPORT,
  driftLimit,
  driftStats,
  driftVerdict,
  followSpeeds,
  heldFrameError,
  longestIrClip,
  parseViewport,
  streamFile,
} from './lib/cameraCheck.mjs';
import { launchBrowser } from './lib/probeBrowser.mjs';
import { startPreview } from './lib/previewServer.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const { values: args } = parseArgs({
  options: {
    apartment: { type: 'string', default: 'apt-1' },
    check: { type: 'boolean', default: false },
    panel: { type: 'boolean', default: false },
    times: { type: 'string' },
    seconds: { type: 'string', default: '20' },
    timeout: { type: 'string', default: '120000' },
    port: { type: 'string', default: '4400' },
    gl: { type: 'string', default: 'swiftshader' },
    out: { type: 'string', default: 'screenshots/camera' },
    viewport: { type: 'string', default: DEFAULT_VIEWPORT },
  },
});
const viewport = parseViewport(args.viewport);

async function readStream(file) {
  try {
    return JSON.parse(await readFile(join(root, 'dist', file), 'utf8'));
  } catch {
    return null;
  }
}

/**
 * Wait until the scene is ready and, in a clip, the camera panel shows a
 * frame for the moment. False when the scene never reports ready.
 */
async function waitForPanel(page, inClip) {
  const ready = await page
    .waitForSelector('[data-scene-ready="true"]', { timeout: Number(args.timeout) })
    .then(() => true)
    .catch(() => false);
  if (!ready || !inClip) return ready;
  await page
    .waitForFunction(
      () => {
        const v = document.querySelector('video[data-shown="true"]');
        return Boolean(v && v.readyState >= 2 && !v.seeking);
      },
      null,
      { timeout: Number(args.timeout) },
    )
    .catch(() => console.warn('camera_check: the panel showed no frame in time'));
  return true;
}

const apartment = args.apartment;
const file = streamFile(apartment);
const outDir = resolve(root, args.out, apartment);
await mkdir(outDir, { recursive: true });
const server = await startPreview(root, Number(args.port));
const { browser, mode, renderer } = await launchBrowser(args.gl);
const stream = await readStream(file);
const ir = stream ? stream.clips.filter((c) => c.channels.ir) : [];
console.log(
  `camera_check of ${apartment} on ${mode} (${renderer}) at ${viewport.width}x${viewport.height}; stream: ${stream ? `${ir.length} IR clips at ${stream.fps} fps` : 'absent'}`,
);
let failures = [];
if (!stream) failures.push(`no camera clips (dist/${file}): the camera panel has nothing to show`);
const times = args.times ? args.times.split(',').map(Number) : stream ? clipMoments(stream) : [];
try {
  const page = await browser.newPage({
    viewport,
    deviceScaleFactor: args.panel ? 2 : 1,
  });
  page.on('pageerror', (e) => failures.push(`page error: ${e.message}`));
  for (const t of times) {
    const clip = stream ? clipAt(stream, t) : null;
    await page.goto(cameraShotUrl(server.url, t, apartment), { waitUntil: 'load', timeout: Number(args.timeout) });
    if (!(await waitForPanel(page, Boolean(clip)))) {
      // An error boundary's message, if the page fell over (its Details opened).
      await page.locator('summary', { hasText: 'Details' }).first().click({ timeout: 2000 }).catch(() => {});
      const said = await page
        .evaluate(() => [...document.querySelectorAll('details')].map((d) => d.innerText).join(' | '))
        .catch(() => '');
      const path = join(outDir, `camera_${t}_not_ready.png`);
      await page.screenshot({ path, timeout: Number(args.timeout) });
      failures.push(`t=${t}: the scene never reported ready (${path}, at ${page.url()})${said ? `: ${said}` : ''}`);
      continue;
    }
    await page.waitForTimeout(3500); // the camera glide settles
    const path = join(outDir, `camera_${t}.png`);
    await page.screenshot({ path, timeout: Number(args.timeout) });
    if (args.panel && clip) {
      const close = join(outDir, `camera_${t}_panel.png`);
      await page.locator('video[data-shown="true"]').locator('..').screenshot({ path: close, timeout: Number(args.timeout) });
      console.log(`  t=${t}: close-up ${close}`);
    }
    const caption = await page
      .locator('text=/Ceiling camera ·|Physics frame at/')
      .first()
      .textContent()
      .catch(() => null);
    const videoTime = await page
      .evaluate(() => document.querySelector('video[data-shown="true"]')?.currentTime ?? null)
      .catch(() => null);
    const frame = clip ? heldFrameError(videoTime, t, clip) : null;
    if (frame !== null && frame > 1)
      failures.push(`t=${t}: panel video is ${frame.toFixed(2)} frames off in clip ${clip.id}`);
    if (!clip && videoTime !== null)
      failures.push(`t=${t}: outside every clip, yet the panel shows video at ${videoTime.toFixed(3)} s`);
    console.log(
      `  t=${t}: ${path}  [${caption ?? 'no caption'}] ${clip ? `clip ${clip.id}` : 'no clip'}, video ${videoTime?.toFixed(3) ?? 'none'} s` +
        (frame === null ? '' : ` (${frame.toFixed(2)} frames from t)`),
    );
  }
  // Every site speed at which the video plays along (clock.ts PLAYBACK_SPEEDS,
  // videoSync follow mode), on the longest IR clip from a second in. A fresh
  // page per speed, so playback state (paused by the shots above) does not
  // carry over.
  const clip = args.check && stream ? longestIrClip(stream) : null;
  for (const speed of clip ? followSpeeds() : []) {
    const live = await browser.newPage({ viewport });
    live.on('pageerror', (e) => failures.push(`page error at ${speed}×: ${e.message}`));
    await live.goto(`${server.url}#/twin?apt=${apartment}&t=${clip.t0 + 1}&speed=${speed}&view=camera`, {
      waitUntil: 'load',
      timeout: Number(args.timeout),
    });
    if (!(await waitForPanel(live, true))) {
      failures.push(`playing clip ${clip.id} at ${speed}×: the scene never reported ready`);
      await live.close();
      continue;
    }
    const play = live.getByRole('button', { name: 'Play (space)' });
    if (await play.count()) await play.first().click();
    // Until the panel's video plays (2 s at most): its start-up is not drift.
    await live
      .waitForFunction(() => {
        const v = document.querySelector('video[data-shown="true"]');
        return Boolean(v && !v.paused && !v.seeking);
      }, null, { timeout: 2000 })
      .catch(() => {});
    const { step, samples } = await live.evaluate(async (seconds) => {
      const out = [];
      const end = performance.now() + seconds * 1000;
      let step = NaN;
      while (performance.now() < end) {
        const input = document.querySelector('input[aria-label="Playback position"]');
        const v = document.querySelector('video[data-shown="true"]');
        if (input) step = Number(input.step);
        if (input && v) out.push({ t: Number(input.value), videoTime: v.currentTime });
        await new Promise((r) => setTimeout(r, 100));
      }
      return { step, samples: out };
    }, Number(args.seconds));
    const stats = driftStats(samples, clip);
    const limitS = driftLimit(speed, clip.fps, step);
    console.log(
      `  drift at ${speed}× in clip ${clip.id}: ${stats.samples} samples over ${stats.advancedS.toFixed(1)} s of recording, p50 ${stats.p50.toFixed(3)} s, p95 ${stats.p95.toFixed(3)} s, max ${stats.max.toFixed(3)} s (limit ${limitS.toFixed(3)} s)`,
    );
    failures = failures.concat(driftVerdict(stats, { limitS }).map((f) => `${speed}× in clip ${clip.id}: ${f}`));
    await live.close();
  }
} finally {
  await browser.close();
  await server.close();
}
console.log(failures.length ? `FAIL:\n  ${failures.join('\n  ')}` : 'PASS');
if (failures.length && (args.check || !stream)) process.exit(1);
