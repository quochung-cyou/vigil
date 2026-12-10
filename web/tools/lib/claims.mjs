/**
 * The claims registry, for tools/probe_claims.mjs. Pure, tested in claims.test.mjs.
 *
 * A *watched* phrase is a capability claim the audit found unbacked (each maps to
 * its ledger id). It may appear on a page only if docs/audit/claims.json registers
 * it for that route with evidence that resolves: a repository file, optionally
 * with a JSON key path ("web/public/qnx/calls.json#timestamps") or a Markdown
 * heading anchor ("docs/QNX.md#closed-loop").
 *
 * Assertions: hardware part labels stay off every page but the Hardware page (C-21);
 * a sentence that says the product ran on QNX names QEMU (REAL-01: every QNX run so far is
 * QNX 8.0 x86_64 in QEMU, never ARM or a device); a page that says the robot fetches, tows or
 * delivers the walker also shows the descope notice (REAL-01: descoped on 2026-11-15).
 */
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

/** Capability phrases (lower case) and the audit finding each one was. */
export const WATCHED = [
  { phrase: 'two-way audio', id: 'M-10' },
  { phrase: 'measured rate', id: 'D-04' },
  { phrase: 'tracked', id: 'C-18' },
  { phrase: 'video call', id: 'A-19' },
  { phrase: 'not yet in the loop', id: 'D-01' },
  { phrase: 'objects the perception model reports', id: 'B-02' },
  { phrase: 'point cloud from the body model', id: 'B-03' },
  { phrase: 'runs vigil-perception', id: 'D-02' },
  // The claims audit of 2026-11-14 (REAL-01, docs/audit/2026-11-12/ROUTING.md).
  { phrase: 'real physics', id: 'REAL-01' },
  { phrase: 'running qnx', id: 'REAL-01' },
  { phrase: 'hardware-in-the-loop', id: 'REAL-01' },
  { phrase: 'live push', id: 'REAL-01' },
  { phrase: 'measured by radar', id: 'REAL-01' },
  { phrase: 'as the room node saw it', id: 'REAL-01' },
  { phrase: 'validated', id: 'REAL-01' },
  { phrase: 'latency, product path', id: 'REAL-01' },
  { phrase: 'falls detected', id: 'REAL-01' },

  // Confirming a map signs off its zones only; the rest it records waits for the manager's own
  // sign-off (vigil-cloud confirm_map, ledger N-35).
  { phrase: 'signs off the map', id: 'N-35' },
  { phrase: 'signs off the furniture', id: 'N-35' },
  { phrase: 'signs off the care places', id: 'N-35' },
];

/**
 * A claim that something ran on QNX: "ran on QNX", "runs on QNX", "running QNX", "run as QNX
 * processes". A negated one ("not yet run on QNX", "never ran on QNX") claims nothing.
 */
const QNX_RUN = /\b(?:ran|runs|running|run)\b(?:\s+[\w.-]+){0,3}?\s+QNX\b/gi;
const NEGATED = /\b(?:not|never|no|neither|nor)\b(?:\s+\w+){0,2}\s*$/i;

/** The sentences of `text` that claim a QNX run without naming QEMU, where it ran. */
export function qnxRunsWithoutQemu(text) {
  const out = [];
  for (const sentence of text.split(/(?<=[.!?;])\s+|\n+/)) {
    if (/qemu/i.test(sentence)) continue;
    for (const m of sentence.matchAll(QNX_RUN)) {
      if (!NEGATED.test(sentence.slice(0, m.index))) {
        out.push(sentence.trim());
        break;
      }
    }
  }
  return [...new Set(out)];
}

/**
 * A claim that the robot fetches, brings, tows or delivers the walker (walking aid), descoped on
 * 2026-11-15 (docs/results/walker_delivery_descoped.md). The same rule, for the docs, is
 * tools/provenance/docs_checks.py `WALKER_DELIVERY`.
 */
export const WALKER_DELIVERY =
  /\b(?:fetch|fetches|fetched|fetching|bring|brings|bringing|brought|tow|tows|towed|towing|deliver|delivers|delivered|delivering|delivery)\b[^.;\n]{0,40}?\b(?:walker|walking aid|aid)\b|\b(?:walker|walking aid|aid)\b[^.;\n]{0,25}?\b(?:delivered|delivery|brought by the robot|on the hitch|tows|fetches|brings|delivers)\b/i;
/** The descope notice (web/src/data/walkerDescope.ts) every such page must also show. */
export const WALKER_DESCOPED = /descoped on 2026-11-15/i;

/** The sentences of `text` that claim a walker delivery, when the page shows no descope notice. */
export function walkerDeliveryWithoutNotice(text) {
  if (WALKER_DESCOPED.test(text)) return [];
  const out = text
    .split(/(?<=[.!?;])\s+|\n+/)
    .filter((s) => WALKER_DELIVERY.test(s))
    .map((s) => s.trim());
  return [...new Set(out)];
}

/** Exploded-view labels of the robot (scene/robot): Hardware page only. */
export const PART_LABELS = ['DOMED SHELL', 'BUMPER BAND', 'LIGHT RING', 'DRIVE WHEELS'];
export const HARDWARE_ROUTE = '/hardware';

/** Every route segment in routes.tsx ("path: 'twin/:episodeId?'" gives /twin), plus "/". */
export function routesOf(routesSource) {
  const out = ['/'];
  for (const m of routesSource.matchAll(/path:\s*'([a-z][\w-]*)/g)) out.push(`/${m[1]}`);
  return [...new Set(out)];
}

function jsonPathExists(value, path) {
  let v = value;
  for (const key of path.split('.')) {
    if (v === null || typeof v !== 'object' || !(key in v)) return false;
    v = v[key];
  }
  return true;
}

function slug(heading) {
  return heading
    .trim()
    .toLowerCase()
    .replace(/[^\w\s-]/g, '')
    .replace(/\s+/g, '-');
}

/** Whether an evidence reference resolves in the tree at `root`. */
export function evidenceResolves(root, evidence) {
  const [file, anchor] = evidence.split('#');
  if (!file) return false;
  const p = join(root, file);
  if (!existsSync(p)) return false;
  if (!anchor) return true;
  const text = readFileSync(p, 'utf8');
  if (file.endsWith('.json')) return jsonPathExists(JSON.parse(text), anchor);
  return text.split('\n').some((l) => /^#+\s/.test(l) && slug(l.replace(/^#+\s/, '')) === anchor);
}

/** Findings for one page's visible text. */
export function pageFindings(route, text, registry, root) {
  const lower = text.toLowerCase();
  const out = [];
  for (const w of WATCHED) {
    if (!lower.includes(w.phrase)) continue;
    const entry = registry.find((c) => c.route === route && c.phrase === w.phrase);
    if (entry && evidenceResolves(root, entry.evidence)) continue;
    out.push({
      id: w.id,
      check: 'claims',
      key: `${route}:${w.phrase}`,
      message: entry
        ? `"${w.phrase}" is registered, but its evidence ${entry.evidence} does not resolve`
        : `the page says "${w.phrase}" with no registered evidence (docs/audit/claims.json)`,
    });
  }
  if (route !== HARDWARE_ROUTE) {
    for (const label of PART_LABELS) {
      if (text.includes(label)) {
        out.push({
          id: 'C-21',
          check: 'claims',
          key: `${route}:${label}`,
          message: `hardware part label "${label}" is in the page text outside the Hardware page`,
        });
      }
    }
  }
  for (const sentence of qnxRunsWithoutQemu(text)) {
    out.push({
      id: 'REAL-01',
      check: 'claims',
      key: `${route}:qnx-run:${sentence.slice(0, 80)}`,
      message: `says the product ran on QNX without naming QEMU, where every QNX run so far ran: "${sentence.slice(0, 160)}"`,
    });
  }
  for (const sentence of walkerDeliveryWithoutNotice(text)) {
    out.push({
      id: 'REAL-01',
      check: 'claims',
      key: `${route}:walker-delivery:${sentence.slice(0, 80)}`,
      message: `says the robot delivers the walker with no descope notice on the page (descoped on 2026-11-15): "${sentence.slice(0, 160)}"`,
    });
  }
  return out;
}
