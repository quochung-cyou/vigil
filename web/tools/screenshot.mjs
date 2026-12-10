#!/usr/bin/env node
/**
 * Headless screenshots of every page for review, at 1600×1000 by default.
 *
 *   npm run shots                        build, then shoot the production preview
 *   node tools/screenshot.mjs --dev      shoot the Vite dev server instead (no build)
 *   node tools/screenshot.mjs --only twin,ward --out screenshots/review
 *
 *   node tools/screenshot.mjs --only system --dist /abs/private-build --gl auto
 *   node tools/screenshot.mjs --only hardware --click Assembled --wheel=-6 --suffix=-close
 *       a state to review: buttons clicked by their visible text, the stage zoomed by wheel steps
 *   node tools/screenshot.mjs --route system=/system --scroll-to 'E-Call pendant reach'
 *       a view further down a panel, scrolled to and waited for (deferred canvases mount then)
 *   node tools/screenshot.mjs --route perception=/perception --hover 'new frames of the same room layout, not unseen rooms'
 *       the pointer resting on the text's element (its hover state, e.g. a tooltip), after any scroll
 *   node tools/screenshot.mjs --route apt-1=/resident/resident-1 --hover-selector '[data-false-alert]'
 *       the same on the first element a CSS selector matches (one with no text, e.g. a marker)
 *   node tools/screenshot.mjs --route care-home=/t/demo/s/<site> --hover-selector 'span[data-false-alert]' \
 *       --hover-wait '[role="tooltip"][data-open="true"]'
 *       a playback bar's false tick, under the bar's range input, with the bubble it opens waited for
 *   node tools/screenshot.mjs --route care-home=/t/demo/s/<site> --route apt-1-family=/t/demo/a/<apt>?lens=family
 *       routes the plan does not list (name=/route?query each), in place of the plan;
 *       --wait-for '[data-scene-ready="true"]' waits for the 3D scene, not the page's placeholder
 *
 * Uses Playwright's already-installed Chromium (PLAYWRIGHT_BROWSERS_PATH,
 * default ~/tools/playwright-browsers, a private install), SwiftShader WebGL
 * unless --gl names a GPU mode (lib/probeBrowser); it never downloads. The
 * preview binds a free port (--port 0) and serves --dist (a private build
 * no other tool rebuilds underneath the shots).
 * Exits non-zero if a page throws or logs a console error. Under --gl auto, a shot whose GPU
 * backend lost its WebGL context runs again in SwiftShader (lib/probeBrowser openSession), with a line saying so.
 */
import { mkdir } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { openSession } from './lib/probeBrowser.mjs';
import { startDev, startPreview } from './lib/previewServer.mjs';
import { buildShotPlan, filterShots, routeShots, shotUrl } from './lib/shotPlan.mjs';
import { readSiteRecording } from './lib/siteRecording.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

const { values: args } = parseArgs({
  options: {
    dev: { type: 'boolean', default: false },
    // 0: the OS picks a free port, so shots never collide with another tool's server.
    port: { type: 'string', default: '0' },
    dist: { type: 'string', default: 'dist' },
    gl: { type: 'string', default: 'swiftshader' },
    only: { type: 'string', default: '' },
    out: { type: 'string', default: 'screenshots' },
    width: { type: 'string', default: '1600' },
    height: { type: 'string', default: '1000' },
    timeout: { type: 'string', default: '90000' },
    // A state to review: click controls by their visible text (in order), then zoom the stage by
    // mouse-wheel steps at the viewport centre (negative: in), before each shot.
    click: { type: 'string', multiple: true, default: [] },
    // Scroll the text's element into view first (a view further down a panel), then wait for
    // every 3D scene on the page to be ready.
    'scroll-to': { type: 'string', default: '' },
    // Shots of routes the plan does not list, `name=/route?query` each (routeShots).
    route: { type: 'string', multiple: true, default: [] },
    // What every shot waits for instead of its own (e.g. '[data-scene-ready="true"]' for 3D
    // pages whose loading placeholder already says the page is ready).
    'wait-for': { type: 'string', default: '' },
    // Rest the pointer on the text's element (scrolled into view) before the shot: its hover state.
    hover: { type: 'string', default: '' },
    // The same on the first element a CSS selector matches (one with no text of its own, e.g. a
    // timeline marker: '[data-false-alert]'), scrolled into view first. The pointer goes to its
    // centre even when another element lies over it (a playback bar's tick under the range
    // input): that element gets the hover.
    'hover-selector': { type: 'string', default: '' },
    // After --hover-selector, wait for this selector (what the hover opens, e.g. a bubble).
    'hover-wait': { type: 'string', default: '' },
    wheel: { type: 'string', default: '0' },
    suffix: { type: 'string', default: '' },
  },
});

async function readRecording() {
  try {
    return await readSiteRecording();
  } catch {
    console.warn('screenshot: no recording found; the twin will show its empty state.');
    return null;
  }
}

async function startServer() {
  const port = Number(args.port);
  return args.dev ? startDev(root, port) : startPreview(root, port, args.dist);
}

async function shoot(session, baseUrl, shot, outDir, problems) {
  const page = await session.newPage({
    viewport: { width: Number(args.width), height: Number(args.height) },
    deviceScaleFactor: 1,
  });
  page.on('pageerror', (error) => problems.push(`${shot.name}: ${error.message}`));
  page.on('console', (msg) => {
    if (msg.type() === 'error') problems.push(`${shot.name}: console: ${msg.text()}`);
  });
  // The site must never fetch from anywhere but itself (no CDNs, fonts or models).
  const origin = new URL(baseUrl).origin;
  page.on('request', (request) => {
    const url = request.url();
    if (/^(data|blob):/.test(url)) return;
    if (new URL(url).origin !== origin) problems.push(`${shot.name}: external request: ${url}`);
  });
  const started = Date.now();
  await page.goto(shotUrl(baseUrl, shot), { waitUntil: 'load' });
  try {
    // Under --gl auto a lost GPU context ends the wait at once: the shot reruns in SwiftShader.
    if (
      await session.orLost(page.waitForSelector(shot.waitFor, { timeout: Number(args.timeout) }))
    ) {
      await page.close();
      return;
    }
  } catch {
    console.warn(`screenshot: ${shot.name}: ${shot.waitFor} did not appear; shooting anyway.`);
  }
  for (const text of args.click) {
    await page.getByText(text, { exact: true }).first().click();
    await page.waitForTimeout(400);
  }
  if (args['scroll-to']) {
    // A view further down a panel: scrolled into view, then its own 3D scene (if any) waited for.
    const target = page.getByText(args['scroll-to'], { exact: true }).first();
    await target.scrollIntoViewIfNeeded();
    // Every 3D stage now on screen is ready (one further down may stay unmounted until scrolled to).
    await page.waitForFunction(
      () => {
        const view = globalThis.innerHeight;
        return [...globalThis.document.querySelectorAll('[data-quality]')].every((el) => {
          const r = el.getBoundingClientRect();
          return r.bottom < 0 || r.top > view || el.getAttribute('data-scene-ready') === 'true';
        });
      },
      null,
      { timeout: Number(args.timeout) },
    );
  }
  if (args.hover) {
    // A substring: the element may hold more text than it shows (a hidden tooltip).
    await page.getByText(args.hover).first().hover();
    // Past the hover state's transition delay.
    await page.waitForTimeout(600);
  }
  if (args['hover-selector']) {
    const target = page.locator(args['hover-selector']).first();
    // The element may come with data that loads after the page says it is ready.
    await target.scrollIntoViewIfNeeded({ timeout: Number(args.timeout) });
    await target.hover({ force: true, timeout: Number(args.timeout) });
    // What the hover opens, when named: on a busy page it can show well after the pointer moved.
    if (args['hover-wait']) {
      await page.waitForSelector(args['hover-wait'], { timeout: Number(args.timeout) });
    }
    await page.waitForTimeout(600);
    // Forced, the pointer rests on the element's centre whatever lies over it: say what does,
    // and which tooltips show (role=tooltip, not transparent), so a shot without one says why.
    const box = await target.boundingBox();
    if (box) {
      const seen = await page.evaluate(
        ([x, y]) => {
          const doc = globalThis.document;
          const el = doc.elementFromPoint(x, y);
          const cls = el?.getAttribute('class');
          const shown = [...doc.querySelectorAll('[role="tooltip"]')].filter(
            (t) => Number(globalThis.getComputedStyle(t).opacity) > 0,
          ).length;
          const over = el
            ? `<${el.tagName.toLowerCase()}${cls ? ` class="${cls}"` : ''}>`
            : 'nothing';
          return `is over ${over}; tooltips shown: ${shown}`;
        },
        [box.x + box.width / 2, box.y + box.height / 2],
      );
      console.log(`screenshot: ${shot.name}: the pointer on ${args['hover-selector']} ${seen}`);
    }
  }
  const wheel = Number(args.wheel);
  if (wheel !== 0) {
    await page.mouse.move(Number(args.width) / 2, Number(args.height) / 2);
    for (let i = 0; i < Math.abs(wheel); i++) {
      await page.mouse.wheel(0, Math.sign(wheel) * 120);
      await page.waitForTimeout(60);
    }
  }
  if (await session.orLost(page.waitForTimeout(shot.settleMs))) {
    await page.close();
    return;
  }
  const path = join(outDir, `${shot.name}${args.suffix}.png`);
  try {
    // Software WebGL on a busy machine can take long to composite a frame.
    await page.screenshot({ path, timeout: Number(args.timeout) });
    console.log(
      `  ${shot.name.padEnd(24)} ${((Date.now() - started) / 1000).toFixed(1)} s  ${path}`,
    );
  } catch (error) {
    problems.push(
      `${shot.name}: screenshot failed: ${error instanceof Error ? error.message.split('\n')[0] : error}`,
    );
  } finally {
    await page.close();
  }
}

const outDir = resolve(root, args.out);
await mkdir(outDir, { recursive: true });
const planned =
  args.route.length > 0
    ? routeShots(args.route)
    : filterShots(buildShotPlan(await readRecording()), args.only);
const shots = args['wait-for']
  ? planned.map((s) => ({ ...s, waitFor: args['wait-for'] }))
  : planned;
const server = await startServer();
const session = await openSession(args.gl);
const { mode, renderer } = session;
const problems = [];
console.log(
  `screenshot: ${shots.length} shots from ${server.url} into ${outDir} (${mode}: ${renderer ?? 'no WebGL2'})`,
);
try {
  for (const shot of shots) {
    let found = [];
    await shoot(session, server.url, shot, outDir, found);
    // A shot the GPU's lost context broke runs again in SwiftShader (--gl auto only).
    if (await session.rerun(shot.name)) {
      found = [];
      await shoot(session, server.url, shot, outDir, found);
    }
    problems.push(...found);
  }
} finally {
  await session.close();
  await server.close();
}
if (problems.length > 0) {
  console.error(`screenshot: ${problems.length} problem(s):`);
  for (const p of problems) console.error(`  - ${p}`);
  process.exitCode = 1;
}
