#!/usr/bin/env node
/**
 * Screenshots of the care-home wing page (#/wing) at chosen moments of the
 * night, driven through the page's own controls (camera segments, apartment
 * tiles), rendered in SwiftShader (software WebGL) unless --gl names a GPU mode. Build first.
 *
 *   node tools/wing_shots.mjs                     all shots into screenshots/wing
 *   node tools/wing_shots.mjs --only follow-fall  one shot
 *   node tools/wing_shots.mjs --check             exit 1 on page or console errors
 *   node tools/wing_shots.mjs --gl gpu-vulkan     on the GPU: only in the shared GPU's idle windows
 *                                                 (tools/optics/gpu_window.py's rule; the user's
 *                                                 compute jobs hold it, GPU Chrome beside them is torn down)
 *
 * Times are recording seconds of wing_night.json (02:00 = 0 s).
 */
/* global document, getComputedStyle -- used only inside functions Playwright evaluates in the page */
import { mkdir } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { openSession } from './lib/probeBrowser.mjs';
import { startPreview } from './lib/previewServer.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

const { values: args } = parseArgs({
  options: {
    check: { type: 'boolean', default: false },
    only: { type: 'string', default: '' },
    gl: { type: 'string', default: 'swiftshader' },
    port: { type: 'string', default: '4396' },
    out: { type: 'string', default: 'screenshots/wing' },
    width: { type: 'string', default: '1600' },
    height: { type: 'string', default: '1000' },
    settle: { type: 'string', default: '4500' },
    // Print the element stack at a screen point (x,y) of each shot: which layer is on top there.
    point: { type: 'string', default: '' },
    timeout: { type: 'string', default: '120000' },
  },
});

/** What to show: playback time, camera segment, and an apartment tile to click (zoom). */
const SHOTS = [
  { name: 'overview', t: 30, camera: 'Overview' },
  { name: 'follow-fall', t: 145, camera: 'Follow alarms' },
  { name: 'apartment', t: 765, tile: /^Room 4:/ },
  { name: 'follow-bathroom', t: 765, camera: 'Follow alarms' },
  { name: 'apartment-quiet', t: 30, tile: /^Room 1:/ },
];

const shots = SHOTS.filter((s) => !args.only || args.only.split(',').includes(s.name));
const outDir = resolve(root, args.out);
await mkdir(outDir, { recursive: true });
const server = await startPreview(root, Number(args.port));
const session = await openSession(args.gl);
console.log(
  `wing_shots: ${shots.length} shot(s) on ${session.mode} (${session.renderer ?? 'no WebGL2'}) into ${outDir}`,
);
const problems = [];

/** One shot; its problems go to `found`. */
async function shoot(shot, found) {
  const page = await session.newPage({
    viewport: { width: Number(args.width), height: Number(args.height) },
    deviceScaleFactor: 1,
  });
  try {
    page.on('pageerror', (e) => found.push(`${shot.name}: ${e.message}`));
    page.on('console', (m) => {
      if (m.type() === 'error') found.push(`${shot.name}: console: ${m.text().slice(0, 200)}`);
    });
    await page.goto(`${server.url}#/wing?t=${shot.t}&paused=1`, { waitUntil: 'load' });
    // Under --gl auto a lost GPU context ends the wait at once: the shot reruns in SwiftShader.
    if (await session.orLost(page.waitForSelector('[data-scene-ready="true"]', { timeout: Number(args.timeout) }))) return;
    if (shot.camera) await page.getByRole('radio', { name: shot.camera, exact: true }).click();
    if (shot.tile) await page.getByRole('button', { name: shot.tile }).click();
    if (await session.orLost(page.waitForTimeout(Number(args.settle)))) return;
    if (args.point) {
      const [px, py] = args.point.split(',').map(Number);
      const stack = await page.evaluate(
        ({ x, y }) =>
          document
            .elementsFromPoint(x, y)
            .slice(0, 8)
            .map((el) => {
              const cs = getComputedStyle(el);
              return `${el.tagName.toLowerCase()}.${String(el.className).slice(0, 40)} z=${cs.zIndex} pos=${cs.position}`;
            }),
        { x: px, y: py },
      );
      console.log(`  ${shot.name} at ${args.point}:
    ${stack.join('\n    ')}`);
    }
    const path = join(outDir, `wing-${shot.name}.png`);
    await page.screenshot({ path });
    console.log(`  ${shot.name.padEnd(12)} t=${shot.t}s  ${path}`);
  } catch (e) {
    found.push(`${shot.name}: ${String(e?.message ?? e).split('\n')[0]}`);
  } finally {
    await page.close();
  }
}

try {
  for (const shot of shots) {
    let found = [];
    await shoot(shot, found);
    // A shot the GPU's lost context broke runs again in SwiftShader (--gl auto only).
    if (await session.rerun(shot.name)) {
      found = [];
      await shoot(shot, found);
    }
    problems.push(...found);
  }
} finally {
  await session.close();
  await server.close();
}
for (const p of problems) console.log(`  problem: ${p}`);
if (args.check && problems.length) process.exit(1);
