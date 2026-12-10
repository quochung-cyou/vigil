#!/usr/bin/env node
/**
 * Run the smoothness probe on every 3D page, one after another (parallel
 * runs would share the GPU and skew each other's frame timing), and print
 * one summary row per page. Build first (`npm run probe:pages` does).
 * Each run is perf_probe's, with this --gl (default swiftshader): GPU timings
 * need --gl gpu-vulkan, and only in the shared GPU's idle windows (perf_probe.mjs).
 *
 *   node tools/probe_pages.mjs                       every page in PAGE_ROUTES
 *   node tools/probe_pages.mjs --routes /,/ward --scale 0.5
 *   node tools/probe_pages.mjs --check               exit 1 if any page fails
 *   node tools/probe_pages.mjs --scenario entry --routes /system,/t/demo/s/<site>
 *                                                    what opening each page costs (entry table)
 *   node tools/probe_pages.mjs --scenario entry --url https://vigil-care-blue.vercel.app/
 *                                                    the same on a deployed site
 *
 * Per-page logs and reports go to --out/<page>.log and --out/<page>/.
 */
import { spawn } from 'node:child_process';
import { createWriteStream } from 'node:fs';
import { mkdir, readFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import {
  formatEntryTable,
  formatTable,
  PAGE_ROUTES,
  reportName,
  summariseEntry,
  summariseReport,
} from './lib/probePages.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const { values: args } = parseArgs({
  allowNegative: true,
  options: {
    routes: { type: 'string', default: PAGE_ROUTES.join(',') },
    scale: { type: 'string', default: '1' },
    port: { type: 'string', default: '4391' },
    dist: { type: 'string', default: 'dist' },
    out: { type: 'string', default: 'screenshots/probe-pages' },
    gl: { type: 'string', default: 'swiftshader' },
    capture: { type: 'boolean', default: true },
    check: { type: 'boolean', default: false },
    // Passed to every perf_probe run (see its header): e.g. --scenario entry --profile.
    scenario: { type: 'string', default: 'auto' },
    url: { type: 'string' },
    from: { type: 'string' },
    profile: { type: 'boolean', default: false },
    timeout: { type: 'string', default: '120000' },
  },
});

function runProbe(route, outDir, logPath) {
  const argv = [
    join(root, 'tools/perf_probe.mjs'),
    '--route',
    route,
    '--port',
    args.port,
    '--dist',
    args.dist,
    '--out',
    outDir,
    '--scale',
    args.scale,
    '--gl',
    args.gl,
    '--scenario',
    args.scenario,
    '--timeout',
    args.timeout,
    args.capture ? '--capture' : '--no-capture',
    ...(args.profile ? ['--profile'] : []),
    ...(args.url ? ['--url', args.url] : []),
    ...(args.from ? ['--from', args.from] : []),
  ];
  return new Promise((done) => {
    const log = createWriteStream(logPath);
    const child = spawn(process.execPath, argv, { cwd: root, stdio: ['ignore', 'pipe', 'pipe'] });
    child.stdout.pipe(log, { end: false });
    child.stderr.pipe(log, { end: false });
    child.on('close', (code) => {
      log.end();
      done(code ?? 1);
    });
  });
}

const outRoot = resolve(root, args.out);
await mkdir(outRoot, { recursive: true });
const rows = [];
const entries = [];
for (const route of args.routes.split(',').filter(Boolean)) {
  const name = reportName(route);
  const outDir = join(outRoot, name);
  const logPath = join(outRoot, `${name}.log`);
  const started = Date.now();
  const code = await runProbe(route, outDir, logPath);
  try {
    const report = JSON.parse(await readFile(join(outDir, `${name}.json`), 'utf8'));
    rows.push(summariseReport(route, report));
    entries.push(summariseEntry(route, report));
    const row = rows[rows.length - 1];
    console.log(
      `  ${route.padEnd(12)} ${((Date.now() - started) / 1000).toFixed(0)} s, ${row.failures} failure(s)  ${logPath}`,
    );
  } catch {
    const log = await readFile(logPath, 'utf8').catch(() => '');
    const reason = log.split('\n').find((l) => /^\w*Error\b/.test(l)) ?? 'no report written';
    console.log(`  ${route.padEnd(12)} probe failed (exit ${code}): ${reason}; see ${logPath}`);
    rows.push({
      route,
      failures: 1,
      steadyCompiles: NaN,
      steadyBuffers: NaN,
      leakGrowth: NaN,
      blankRuns: NaN,
      longTasks: NaN,
      maxFrameMs: NaN,
      p95Ms: NaN,
      tier: null,
    });
  }
}
console.log(formatTable(rows));
if (entries.length)
  console.log(`\nentry (ms; MB after the settle phase):\n${formatEntryTable(entries)}`);
const failing = rows.filter((r) => r.failures > 0).map((r) => r.route);
console.log(failing.length ? `FAIL: ${failing.join(', ')} (details in the .log files)` : 'PASS');
if (args.check && failing.length) process.exit(1);
