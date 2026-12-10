#!/usr/bin/env node
/**
 * Read a CPU profile that perf_probe saved (`<route>.entry.cpuprofile`, the
 * entry of a page) and say where the main thread went: by kind, by function
 * (self and total time), charged to the nearest app function, and, with
 * `--callers`, the call chains that reach given functions (work no app frame
 * owns, e.g. three.js maths under the renderer).
 *
 *   node tools/cpuprofile_report.mjs <file.cpuprofile> [--dist dist]
 *   node tools/cpuprofile_report.mjs <file> --callers applyBoneTransform,texSubImage2D
 *   node tools/cpuprofile_report.mjs --check     self-test on a small built-in profile
 *
 * `--dist` names the build the profile ran (its source maps name the app's
 * functions); without it, a production build's frames keep their bundle names.
 */
import { readFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { buildResolver } from './lib/probeSourceMap.mjs';
import {
  callersOf,
  nearestAppTime,
  selfTimeBreakdown,
  topSelfTime,
  topTotalTime,
} from './lib/probeTrace.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const { values: args, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    dist: { type: 'string' },
    callers: { type: 'string', default: '' },
    limit: { type: 'string', default: '16' },
    check: { type: 'boolean', default: false },
  },
});

const isApp = (key) => key.includes(' src/');

/** The report's lines for `profile` (frames named through `resolve`, if given). */
export function report(profile, { resolve: res = null, callers = [], limit = 16 } = {}) {
  const row = (h) =>
    `  ${h.ms.toFixed(0).padStart(7)} ms  ${h.share === undefined ? '' : `${(h.share * 100).toFixed(1).padStart(5)}%  `}${h.key}`;
  const kinds = selfTimeBreakdown(profile, res);
  const lines = [
    `by kind (ms): ${Object.entries(kinds)
      .map(([k, v]) => `${k} ${v.toFixed(0)}`)
      .join(', ')}`,
    'self time:',
    ...topSelfTime(profile, limit, res).map(row),
    'app functions by total time:',
    ...topTotalTime(profile, limit, res, isApp).map(row),
    'charged to the nearest app function:',
    ...nearestAppTime(profile, limit, res, isApp).map(row),
  ];
  for (const name of callers) {
    lines.push(`callers of ${name}:`);
    lines.push(...callersOf(profile, name, { resolve: res }).map(row));
  }
  return lines;
}

if (args.check) {
  const fn = (id, functionName, url, children = []) => ({
    id,
    callFrame: { functionName, url, lineNumber: 0, columnNumber: 0 },
    children,
  });
  const profile = {
    nodes: [
      fn(1, '(root)', '', [2]),
      fn(2, 'render', 'http://h/node_modules/three/x.js', [3]),
      fn(3, 'applyBoneTransform', 'http://h/node_modules/three/x.js'),
    ],
    samples: [3, 3, 2],
    timeDeltas: [1000, 1000, 1000],
  };
  const lines = report(profile, { callers: ['applyBoneTransform'] });
  const want = [
    /^by kind \(ms\): webgl 0, gc 0, json 0, app 0, library 3/,
    /callers of applyBoneTransform:/,
    /2 ms {2}applyBoneTransform node_modules\/three\/x\.js:1 <- render node_modules\/three\/x\.js:1/,
  ];
  for (const re of want) {
    if (!lines.some((l) => re.test(l))) {
      console.error(`check: FAIL, no line matches ${re}\n${lines.join('\n')}`);
      process.exit(1);
    }
  }
  console.log('check: OK');
  process.exit(0);
}

const [file] = positionals;
if (!file) {
  console.error('give a .cpuprofile file (see the header), or --check');
  process.exit(2);
}
const profile = JSON.parse(await readFile(file, 'utf8'));
let res = null;
if (args.dist) {
  const maps = await buildResolver(resolve(root, args.dist));
  await maps.load(profile.nodes.map((n) => n.callFrame.url).filter(Boolean));
  res = maps.resolve;
}
const callers = args.callers.split(',').filter(Boolean);
for (const line of report(profile, { resolve: res, callers, limit: Number(args.limit) }))
  console.log(line);
