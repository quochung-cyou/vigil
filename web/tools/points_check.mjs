/**
 * Do the point-cloud bodies land on the posed figures? For every character
 * and level-of-detail set the site draws (the twin's LOD0, the ward's
 * LOD1, the wing's three levels on one rig), builds the rig as the site
 * does, poses it with real clips and measures, by CPU skinning (three.js's
 * applyBoneTransform, the GPU's maths), how far each body point is from the
 * posed mesh and each joint dot from its bone (src/scene/people/points/pointsCheck.ts:
 * its sets, clips, POINTS_LIMITS and verdicts, which the gate's node test
 * pointsOnFigures.test.ts applies to the same files with their textures left out).
 *
 *   node tools/points_check.mjs           report
 *   node tools/points_check.mjs --check   exit 1 if any figure fails (POINTS_OPEN entries report as open)
 *
 * Runs the Vite dev server and headless Chromium (no rendering needed), in
 * SwiftShader unless --gl names another mode (lib/probeBrowser.mjs).
 */
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { launchBrowser } from './lib/probeBrowser.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const { values: args } = parseArgs({
  options: {
    check: { type: 'boolean', default: false },
    port: { type: 'string', default: '4396' },
    gl: { type: 'string', default: 'swiftshader' },
  },
});

const vite = await import('vite');
const port = Number(args.port);
const server = await vite.createServer({
  root,
  server: { port, strictPort: true },
  logLevel: 'warn',
});
await server.listen();
const { browser, mode, renderer } = await launchBrowser(args.gl);
console.log(`points_check: --gl ${mode}, WebGL ${renderer ?? '(none)'}`);

/**
 * `page.evaluate`, again after the dev server reloads the page: on its first
 * runs it optimises newly met dependencies and reloads, which destroys the
 * evaluation in flight (seen at the first import and at later ones).
 */
async function inPage(page, fn, arg) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await page.evaluate(fn, arg);
    } catch (e) {
      if (attempt >= 4 || !String(e?.message ?? e).includes('Execution context was destroyed'))
        throw e;
      console.warn(
        `points_check: the dev server reloaded the page (attempt ${attempt}); evaluating again`,
      );
      await page.waitForLoadState('load');
      await page.waitForTimeout(3000);
    }
  }
}

/** One set, measured and judged in the page (pointsCheck.ts's own sets, clips and limits). */
function checkSet(page, name) {
  return inPage(
    page,
    async (setName) => {
      const m = await import('/src/scene/people/points/pointsCheck.ts');
      const h = await import('/src/scene/people/human/humanManifest.ts');
      const set = m.pointSets().find((s) => s.name === setName);
      const files = set.lods.map((lod) => `/humans/${h.HUMANS[set.character].file[lod]}`);
      const results = await m.checkCharacterPoints(files, m.checkClips(set.character), 1.3);
      return results.map((r) => ({ ...r, ...m.judgeFigure(set.character, r) }));
    },
    name,
  );
}

let failed = 0;
let open = 0;
try {
  const page = await browser.newPage();
  page.on('pageerror', (e) => console.error(`page error: ${e.message}`));
  await page.goto(`http://localhost:${port}/#/hardware`);
  const names = await inPage(page, async () =>
    (await import('/src/scene/people/points/pointsCheck.ts')).pointSets().map((s) => s.name),
  );
  for (const name of names) {
    for (const r of await checkSet(page, name)) {
      if (r.verdict === 'fail') failed += 1;
      if (r.verdict === 'open') open += 1;
      const label = { ok: 'ok  ', open: 'open', fail: 'FAIL' }[r.verdict];
      console.log(
        `${label} ${name.padEnd(28)} ${r.rig.padEnd(14)} ${r.clip.padEnd(15)} ` +
          `${String(r.points).padStart(6)} pts  mean ${(r.meanM * 1000).toFixed(1)} mm  ` +
          `p99 ${(r.p99M * 1000).toFixed(1)} mm  max ${(r.maxM * 1000).toFixed(1)} mm  ` +
          `joints ${(r.jointMaxM * 1000).toFixed(2)} mm  ` +
          `skeleton ${r.skeletonDots} dots, ${(r.boneDotGapM * 1000).toFixed(1)} mm apart  ` +
          `body dots ${(r.dotSizeM * 1000).toFixed(1)} mm` +
          (r.reasons.length ? `  (${r.reasons.join('; ')})` : ''),
      );
    }
  }
} finally {
  await browser.close();
  await server.close();
}
const openNote = open ? `, ${open} open (POINTS_OPEN)` : '';
console.log(
  failed ? `points_check: ${failed} figure(s) failed${openNote}` : `points_check: OK${openNote}`,
);
if (args.check && failed) process.exitCode = 1;
