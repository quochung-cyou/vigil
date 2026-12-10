/**
 * Page claims probe: load every routed page of a production build in headless
 * Chromium, take its visible text (document.body.innerText, which still includes
 * transparent elements a screen reader reads), and check it against the claims
 * registry (tools/lib/claims.mjs, docs/audit/claims.json).
 *
 *   node tools/probe_claims.mjs --dist DIR --root REPO --out claims.json [--port N (default 0: a free port)]
 *       [--gl swiftshader|auto|gpu-vulkan|gpu-egl (default swiftshader)] [--settle-ms 4000] [--samples 3] [--only /system,/hardware]
 *
 * Prints each page error's message and stack under its route.
 *
 * Writes {"ran": ["claims"], "findings": [...]} for tools/provenance/check.py ratchet.
 * Exits non-zero only if the probe itself fails (a page that does not load).
 */
import { readFile, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { pageFindings, routesOf } from './lib/claims.mjs';
import { openSession } from './lib/probeBrowser.mjs';
import { startPreview } from './lib/previewServer.mjs';

const { values: opt } = parseArgs({
  options: {
    dist: { type: 'string' },
    root: { type: 'string', default: resolve(import.meta.dirname, '../..') },
    out: { type: 'string' },
    port: { type: 'string', default: '0' },
    gl: { type: 'string', default: 'swiftshader' },
    'settle-ms': { type: 'string', default: '4000' },
    samples: { type: 'string', default: '3' },
    only: { type: 'string' },
  },
});
if (!opt.dist || !opt.out) {
  console.error('usage: node tools/probe_claims.mjs --dist DIR --root REPO --out claims.json');
  process.exit(2);
}

const root = resolve(opt.root);
const web = join(root, 'web');
const allRoutes = routesOf(await readFile(join(web, 'src/app/routes.tsx'), 'utf8'));
const only = opt.only ? opt.only.split(',') : null;
const routes = only ? allRoutes.filter((r) => only.includes(r)) : allRoutes;
if (only && routes.length !== only.length) {
  console.error(`--only ${opt.only}: not all are routes (${allRoutes.join(' ')})`);
  process.exit(2);
}
const registry = JSON.parse(await readFile(join(root, 'docs/audit/claims.json'), 'utf8')).claims;
const server = await startPreview(web, Number(opt.port), resolve(opt.dist));
const session = await openSession(opt.gl);
const findings = [];
let failed = 0;

/** One route's findings and page errors (each with its stack), or the reason it did not load. */
async function probeRoute(route) {
  const page = await session.newPage({ viewport: { width: 1600, height: 1000 } });
  const errors = [];
  // Each page error with its stack, so the gate log says what broke and where.
  page.on('pageerror', (e) => errors.push(e?.stack ? String(e.stack) : String(e?.message ?? e)));
  try {
    // 'load', not 'networkidle': pages with camera video keep fetching ranges forever.
    await page.goto(`${server.url}#${route}`, { waitUntil: 'load', timeout: 90_000 });
    // A phrase shown at any moment is shown: sample the text a few times while the page
    // loads its data and scene, and check all of it (a single sample is load-dependent).
    const samples = [];
    for (let i = 0; i < Number(opt.samples); i += 1) {
      // Under --gl auto a lost GPU context stops the sampling at once: the route reruns in SwiftShader.
      if (await session.orLost(page.waitForTimeout(Number(opt['settle-ms'])))) break;
      samples.push(await page.evaluate(() => document.body.innerText));
    }
    return { got: pageFindings(route, samples.join('\n'), registry, root), errors };
  } catch (e) {
    return { got: [], errors, broke: String(e?.message ?? e).split('\n')[0] };
  } finally {
    await page.close();
  }
}

try {
  for (const route of routes) {
    let r = await probeRoute(route);
    // A route the GPU's lost context broke is probed again in SwiftShader (--gl auto only).
    if (await session.rerun(route)) r = await probeRoute(route);
    if (r.broke) {
      console.error(`${route}: ${r.broke}`);
      failed += 1;
      continue;
    }
    findings.push(...r.got);
    console.log(`${route.padEnd(12)} ${r.got.length} finding(s)${r.errors.length ? `, ${r.errors.length} page error(s)` : ''}`);
    for (const [i, err] of r.errors.entries()) {
      console.log(`  page error ${i + 1} on ${route}:\n${err.replace(/^/gm, '    ')}`);
    }
    if (r.errors.length) failed += 1;
  }
} finally {
  await session.close();
  await server.close();
}
const mode = session.mode;
await writeFile(opt.out, `${JSON.stringify({ ran: ['claims'], gl: mode, findings }, null, 1)}\n`);
console.log(`claims: ${findings.length} finding(s) over ${routes.length} routes (${mode})`);
process.exit(failed ? 1 : 0);
