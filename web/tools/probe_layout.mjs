/**
 * Page layout probe: load every routed page of a production build in headless Chromium (SwiftShader,
 * never the GPU), at the desktop width, a phone's and the narrow end of each layout the page's own
 * CSS switches to, and report the text that is clipped, overflows, is squeezed or is covered, the SVG
 * text cut short, past its box or touching another, the SVGs wider than their box, the HTML text a
 * script cut short, and the boxes that scroll down and also sideways or in too small a window
 * (tools/lib/probeLayout.mjs says what counts).
 *
 *   node tools/probe_layout.mjs --dist DIR --root REPO --out layout.json [--port N (default 0: a free port)]
 *       [--gl swiftshader|auto|gpu-vulkan|gpu-egl (default swiftshader)] [--settle-ms 2000] [--samples 2]
 *       [--routes /system,/hardware] [--widths 1600,760] [--phone-routes /clean] [--ready-ms 120000]
 *   node tools/probe_layout.mjs --check [--gl swiftshader]     self-test (the fixture site below)
 *
 * Pages: routesOf(web/src/app/routes.tsx), the claims probe's list, the resident view's family
 * lens (/twin?lens=family), the pairing page with a sticker's link (STICKER_ROUTE), and the system
 * page's levels below the apartment (systemViews: /system?focus=robot and the rest, whose parts are
 * labelled in 3D only there), these at the base widths only. A route that settles on a page already
 * measured (a redirect: /wing and /ward open the care home / does) is not measured again.
 * Widths (baseWidths): 1600 x 1000 (the claims probe's viewport) and a phone's 390 x 664 (PHONE:
 * the narrow end of the layout below the site's narrowest breakpoint, the phone bar's 600 px,
 * web/src/app/AppShell.module.css), and the narrowest px the site's CSS names (narrowestBreakpoint)
 * too were it narrower than a phone's; or --widths; then each page also at the narrowest width of
 * each layout its own width queries switch it to (measureMedia at the first width: the queries
 * whose rules select an element of the page; ownWidths: max-width N gives N + 1, min-width N gives
 * N; the rail's 600 px, the stage pages' floating side columns at 1064 px, StageLayout.module.css),
 * so a layout is measured at its narrow end whichever query starts it; and --phone-routes at a
 * phone's width when --widths leaves it out (the self-test). Each page is loaded fresh at each.
 * Settling without the GPU: after `load`, until the page
 * is entered as perf_probe means it: its own ready marker (data-page-ready, or data-scene-ready,
 * which SceneCanvas sets after 45 frames drawn, in SwiftShader too), no loader on screen, and a 3D
 * canvas's data-scene-ready, for a second; then the fonts and two frames; then `--samples`
 * measures `--settle-ms` apart, and a hit counts only if every one has it.
 * A page that does not say ready within --ready-ms is loaded once more and given twice the wait.
 * If it is still not ready, it is not measured: a page half loaded would pass as clean (#265).
 * The log says `<route>@<width>: not ready after N ms: not measured`, the summary counts it, and
 * the probe exits non-zero, so the gate's layout step fails and waits for a lighter load.
 *
 * Bubbles and menus (#259): after the page at rest, each one it hides is opened, one at a time
 * (markOpenings): a bubble (role tooltip) by the pointer at the middle of what shows of the
 * control that names it (aria-describedby) or holds it, on whatever lies on top there, a menu by
 * a click on its button (aria-expanded="false", with aria-haspopup or aria-controls). Once it is
 * shown and its own fade is over (openedScope), it alone is measured by the same rules,
 * --samples times 200 ms apart, its key `<route>@<width> with <control> "<label>" open: …`; then
 * it is shut (the pointer off it, or Escape). One that has not opened within 3 s, nor on a second
 * try within 6 s, is a finding (did not open), with what the pointer lay on where that was not its
 * control. The page's line and the summary say how many opened of how many. Not on the system
 * page's levels: their panels' bubbles and menus are /system's.
 *
 * Not measured: pages that
 * need the live API (a real organisation's); a cover that takes no pointer (pointer-events: none),
 * which the page's own hit test does not see; the system page's levels at its own widths (1064
 * and 600 px: there it is measured at its apartment only); HTML text a script cut with nothing
 * fuller beside it, which reads as "Loading…" does.
 *
 * Writes {"ran": ["layout"], "findings": [...]} for tools/provenance/check.py ratchet (id SITE-02,
 * check layout; the key `<route>@<width>: <kind>: <element> "<text>"`, open.json's allow list).
 * Exits non-zero only if the probe itself fails (a page that does not load, a page error, or a
 * page not ready on its second load).
 *
 * --check runs this same program on web/tools/testdata/layout/site (a planted page and a clean one,
 * each with bubbles and menus hidden at rest) and compares its findings, its per-page lines and its
 * summary with testdata/layout/expected.json: every planted kind must be found, the clean page must
 * give none. Then once more on the site's
 * page that never says ready (expected.json `notReady`, at a short --ready-ms): it must be loaded
 * twice, not measured, and the probe must exit 1.
 */
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { routesOf } from './lib/claims.mjs';
import { openSession } from './lib/probeBrowser.mjs';
import {
  baseWidths,
  DESKTOP,
  PHONE,
  STICKER_ROUTE,
  layoutFinding,
  markOpenings,
  measureCovered,
  measureLayout,
  measureMedia,
  narrowestBreakpoint,
  openedScope,
  ownWidths,
  pageIdentity,
  sampleHits,
  stableFindings,
  summaryLine,
  systemViews,
  viewportOf,
  whyNotOpened,
} from './lib/probeLayout.mjs';
import { startPreview } from './lib/previewServer.mjs';

const { values: opt } = parseArgs({
  options: {
    dist: { type: 'string' },
    root: { type: 'string', default: resolve(import.meta.dirname, '../..') },
    out: { type: 'string' },
    port: { type: 'string', default: '0' },
    gl: { type: 'string', default: 'swiftshader' },
    'settle-ms': { type: 'string', default: '2000' },
    samples: { type: 'string', default: '2' },
    'ready-ms': { type: 'string', default: '120000' },
    routes: { type: 'string' },
    widths: { type: 'string' },
    'phone-routes': { type: 'string' },
    check: { type: 'boolean', default: false },
  },
});

const FIXTURE = join(import.meta.dirname, 'testdata/layout');
/**
 * Pages no route path names: the resident view's family lens (docs/SITE_MAP.md: a lens of the
 * resident view, not a page of its own; /twin passes its parameters on to the resident view), and
 * the pairing page with a sticker's link (STICKER_ROUTE: what a phone shows after the scan; with
 * no live service here, its "Vigil Cloud is not reachable" view).
 */
const EXTRA_ROUTES = ['/twin?lens=family', STICKER_ROUTE];
/**
 * How long a bubble or menu is given to open and settle, and then to shut: TipBubble's wait is
 * 150 ms and Tooltip's 250 ms, each fade --dur-fast (web/src/ui/*.module.css), so this is ten
 * times the longest of them, for a loaded machine.
 */
const OPEN_MS = 3000;
/** Between the samples of an open bubble or menu: it has already settled (openedScope). */
const OPEN_SAMPLE_MS = 200;

if (opt.check) process.exit(await selfTest());
if (!opt.dist || !opt.out) {
  console.error(
    'usage: node tools/probe_layout.mjs --dist DIR --root REPO --out layout.json (or --check)',
  );
  process.exit(2);
}
process.exit(await probe());

/** The probe: findings into --out; 0 when every page loaded without a page error. */
async function probe() {
  const root = resolve(opt.root);
  const web = join(root, 'web');
  // The system page's levels, measured at the base widths only (their CSS is /system's, which
  // /system is measured at at its own widths too).
  const levels = new Set(systemViews(join(web, 'src')));
  const routes = opt.routes
    ? opt.routes.split(',')
    : [
        ...routesOf(await readFile(join(web, 'src/app/routes.tsx'), 'utf8')),
        ...EXTRA_ROUTES,
        ...levels,
      ];
  let widths;
  if (opt.widths) {
    widths = opt.widths.split(',').map(Number);
  } else {
    const narrow = narrowestBreakpoint(join(web, 'src'));
    widths = baseWidths(narrow);
    const below = widths.length > 2 ? ` and ${widths[2]} px (web/src/${narrow.file})` : '';
    console.log(
      `widths: ${DESKTOP.width} px (desktop) and ${PHONE.width} x ${PHONE.height} px (a phone's)${below}`,
    );
  }
  // Pages also measured at a phone's width when --widths leaves it out (the self-test's).
  const phone = opt['phone-routes'] ? opt['phone-routes'].split(',') : [];
  if (phone.length)
    console.log(`phone: ${PHONE.width} x ${PHONE.height} px for ${phone.join(', ')}`);
  const server = await startPreview(web, Number(opt.port), resolve(opt.dist));
  const session = await openSession(opt.gl);
  const findings = [];
  const pages = new Map();
  // Each page's widths: the base ones, then its own CSS's (ownOf: ownWidths of what measureMedia
  // found at the first width), then the phone's.
  const pageWidths = {};
  const ownOf = {};
  let failed = 0;
  // The page-widths not ready on their second load either: not measured.
  let unready = 0;
  // The bubbles and menus the pages measured hid at rest, and how many of them opened (#259).
  const openings = { marked: 0, opened: 0 };
  const readyMs = Number(opt['ready-ms']);
  try {
    for (const route of routes) {
      const at = [...widths];
      if (phone.includes(route) && !at.includes(PHONE.width)) at.push(PHONE.width);
      // Its bubbles and menus opened one at a time, but on the system page's levels: their panels
      // are /system's, whose bubbles and menus /system opens.
      const opens = !levels.has(route);
      for (let i = 0; i < at.length; i += 1) {
        const width = at[i];
        // At the first width a route may land on a page already measured (a redirect); at the
        // next widths it is measured whatever it shows.
        const seen = i === 0 ? pages : new Map();
        let r = await probePage(session, server.url, route, width, seen, readyMs, opens);
        if (await session.rerun(`${route}@${width}`))
          r = await probePage(session, server.url, route, width, seen, readyMs, opens);
        if (r.notReady) {
          console.log(
            `${route.padEnd(12)} ${width} px: not ready after ${readyMs} ms, loaded once more to wait ${2 * readyMs} ms`,
          );
          r = {
            ...(await probePage(session, server.url, route, width, seen, 2 * readyMs, opens)),
            second: true,
          };
        }
        if (r.notReady) {
          console.log(`${route}@${width}: not ready after ${2 * readyMs} ms: not measured`);
          for (const [k, err] of r.errors.entries())
            console.log(
              `  page error ${k + 1} on ${route} at ${width} px:\n${err.replace(/^/gm, '    ')}`,
            );
          unready += 1;
          failed += 1;
          continue;
        }
        if (r.broke) {
          console.error(`${route}@${width}: ${r.broke}`);
          failed += 1;
          continue;
        }
        if (r.same) {
          console.log(
            `${route.padEnd(12)} the same page as ${r.same} (${r.page}): not measured again`,
          );
          break;
        }
        if (i === 0) {
          pages.set(r.page, route);
          const own = levels.has(route) ? [] : ownWidths(r.media).filter((w) => !at.includes(w));
          if (own.length) {
            console.log(
              `${route.padEnd(12)} also at ${own.join(', ')} px, where its own CSS switches layout (@media ${r.media.join(', @media ')})`,
            );
          }
          at.splice(widths.length, 0, ...own);
          pageWidths[route] = at;
          ownOf[route] = own;
        }
        findings.push(...r.got);
        const ready = `ready in ${(r.readyMs / 1000).toFixed(1)} s${r.second ? ', on its second load' : ''}`;
        const o = r.openings;
        if (o)
          [openings.marked, openings.opened] = [
            openings.marked + o.marked,
            openings.opened + o.opened,
          ];
        const opened = o?.marked ? `, ${o.opened} of ${o.marked} bubble(s) and menu(s) opened` : '';
        const errors = r.errors.length ? `, ${r.errors.length} page error(s)` : '';
        console.log(
          `${route.padEnd(12)} ${width} px: ${r.got.length} finding(s) (${ready}${opened})${errors}`,
        );
        for (const f of r.got) console.log(`  ${f.key}`);
        for (const [k, err] of r.errors.entries()) {
          console.log(
            `  page error ${k + 1} on ${route} at ${width} px:\n${err.replace(/^/gm, '    ')}`,
          );
        }
        if (r.errors.length) failed += 1;
      }
    }
  } finally {
    await session.close();
    await server.close();
  }
  const mode = session.mode;
  await writeFile(
    opt.out,
    `${JSON.stringify({ ran: ['layout'], gl: mode, widths, phone: { ...PHONE, routes: phone }, pageWidths, findings }, null, 1)}\n`,
  );
  const own = new Map();
  for (const list of Object.values(ownOf)) for (const w of list) own.set(w, (own.get(w) ?? 0) + 1);
  const ownCounts = [...own].sort(([a], [b]) => b - a);
  const notMeasured = unready ? { count: unready, ms: 2 * readyMs } : null;
  console.log(
    summaryLine(findings.length, pages.size, widths, mode, phone, ownCounts, notMeasured, openings),
  );
  return failed ? 1 : 0;
}

/**
 * One route at one width: its page (as it settled), its findings and page errors, or why it broke;
 * `same` (the route that measured it) when it lands on a page of `seen`; `notReady` when it did
 * not say ready within `readyMs` (not measured); with `opens`, its bubbles and menus measured open
 * too (`openings`: how many it has, how many opened; openingFindings). The address is read once it
 * has held still for a second (redirects land), so a redirect skips the wait for ready, and again
 * after ready (a redirect that comes later).
 */
async function probePage(session, url, route, width, seen, readyMs, opens) {
  const page = await session.newPage({ viewport: viewportOf(width) });
  const errors = [];
  page.on('pageerror', (e) => errors.push(e?.stack ? String(e.stack) : String(e?.message ?? e)));
  try {
    const t0 = Date.now();
    // 'load', not 'networkidle': pages with camera video keep fetching ranges forever.
    await page.goto(`${url}#${route}`, { waitUntil: 'load', timeout: 90_000 });
    let identity = pageIdentity(await settledHash(page));
    if (seen.has(identity)) return { page: identity, same: seen.get(identity) };
    const ready = await waitReady(session, page, readyMs);
    if (ready === 'lost') return { got: [], errors, broke: 'the WebGL context was lost' };
    if (!ready) return { page: identity, notReady: true, got: [], errors };
    const tookMs = Date.now() - t0;
    await page.evaluate(() =>
      document.fonts.ready.then(
        () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))),
      ),
    );
    identity = pageIdentity(await page.evaluate(() => location.hash));
    if (seen.has(identity)) return { page: identity, same: seen.get(identity) };
    const samples = [];
    for (let i = 0; i < Number(opt.samples); i += 1) {
      if (await session.orLost(page.waitForTimeout(Number(opt['settle-ms'])))) {
        return { got: [], errors, broke: 'the WebGL context was lost' };
      }
      const layout = await page.evaluate(measureLayout, 1);
      samples.push(sampleHits(layout, await page.evaluate(measureCovered, 1)));
    }
    const media = await page.evaluate(measureMedia);
    const got = stableFindings(route, width, samples);
    const openings = opens ? await openingFindings(session, page, route, width) : null;
    if (openings?.lost) return { got: [], errors, broke: 'the WebGL context was lost' };
    if (openings) got.push(...openings.got);
    return { page: identity, readyMs: tookMs, got, media, openings, errors };
  } catch (e) {
    return { got: [], errors, broke: String(e?.message ?? e).split('\n')[0] };
  } finally {
    await page.close();
  }
}

/**
 * The page's bubbles and menus measured open (#259), one at a time (markOpenings): a bubble by
 * hovering its control, a menu by clicking its button. Once it is open and settled (openedScope),
 * only it is measured, --samples times OPEN_SAMPLE_MS apart, and a hit counts only if every sample
 * has it (stableFindings), keyed with its control. One that has not opened within OPEN_MS, nor
 * on a second try within twice it (a page under load, as #265 loads a page again), is a finding
 * (did not open). Each is shut before the next. `marked`: how many the page has, `opened`: how
 * many opened; `lost` when the WebGL context was lost.
 */
async function openingFindings(session, page, route, width) {
  const marked = await page.evaluate(markOpenings);
  const got = [];
  let opened = 0;
  for (const o of marked) {
    let tried = { scope: null };
    for (let k = 0; k < 2 && !tried.scope; k += 1) {
      tried = await openOne(page, o, OPEN_MS * 2 ** k);
      if (!tried.scope) await shut(page, o);
    }
    if (!tried.scope) {
      const { tag, cls, label } = o.control;
      const hit = { kind: 'unopened', tag, cls, text: label, how: o.how, ms: OPEN_MS * 2 };
      got.push(layoutFinding(route, width, { ...hit, why: tried.why }));
      continue;
    }
    opened += 1;
    const open = {
      how: o.how,
      control: { tag: o.control.tag, cls: o.control.cls },
      label: o.control.label,
    };
    const options = { tolerance: 1, scope: tried.scope };
    const samples = [];
    for (let i = 0; i < Number(opt.samples); i += 1) {
      if (i && (await session.orLost(page.waitForTimeout(OPEN_SAMPLE_MS)))) return { lost: true };
      const layout = await page.evaluate(measureLayout, options);
      const hits = sampleHits(layout, await page.evaluate(measureCovered, options));
      samples.push(hits.map((h) => ({ ...h, open })));
    }
    got.push(...stableFindings(route, width, samples));
    await shut(page, o);
  }
  return { marked: marked.length, opened, got };
}

/**
 * Opens `opening` (markOpenings') once: the pointer at the middle of what shows of its control,
 * scrolled into view (its box, or an empty one's nearest ancestor's with a box), on whatever lies
 * on top there, as a user's would be; or a click on its button. Then waits `ms` for it to open
 * and settle. A playback bar's false alert tick is such a control: its bubble's trigger is an
 * empty span at the tick's left edge, which Playwright's hover will not point at (it waits for a
 * box that is not empty), and the tick lies under the bar's range input, which opens the bubble
 * of the false alert tick nearest the pointer. `scope`: what it opened (openedScope), or null and
 * `why` (whyNotOpened).
 */
async function openOne(page, opening, ms) {
  const control = page.locator(`[data-layout-open="${opening.n}"]`);
  let at = null;
  try {
    if (opening.how === 'hover') {
      at = await control.evaluate((el) => {
        for (let a = el; a; a = a.parentElement) {
          if (a.getBoundingClientRect().width === 0 || a.getBoundingClientRect().height === 0)
            continue;
          a.scrollIntoView({ block: 'nearest', inline: 'nearest' });
          const r = a.getBoundingClientRect();
          return [r.left + r.width / 2, r.top + r.height / 2];
        }
        return null;
      });
      if (!at) return { scope: null, why: 'its control has no box on the page' };
      await page.mouse.move(at[0], at[1]);
    } else await control.click({ force: true, timeout: ms });
    const open = await page.waitForFunction(openedScope, opening, {
      timeout: ms,
      polling: 100,
    });
    return { scope: await open.jsonValue() };
  } catch (e) {
    if (e?.name !== 'TimeoutError') throw e;
    return { scope: null, why: await page.evaluate(whyNotOpened, { ...opening, at }) };
  }
}

/**
 * Shuts `opening`: the pointer off it, to the viewport's top left corner, for a bubble; for a menu
 * Escape, then its button again if it still says open, and its focus dropped (a focused control
 * in a bubble's anchor would hold that bubble open). Waits OPEN_MS at most for it to be shut.
 */
async function shut(page, opening) {
  const isShut = (o) => {
    const control = document.querySelector(`[data-layout-open="${o.n}"]`);
    if (o.how === 'click') return control?.getAttribute('aria-expanded') !== 'true';
    const tip = document.querySelector(`[data-layout-shut="${o.n}"]`);
    if (!tip || tip.getClientRects().length === 0) return true;
    for (let a = tip; a && a.nodeType === Node.ELEMENT_NODE; a = a.parentElement)
      if (getComputedStyle(a).opacity === '0') return true;
    return getComputedStyle(tip).visibility !== 'visible';
  };
  const until = (ms) =>
    page.waitForFunction(isShut, opening, { timeout: ms, polling: 100 }).then(
      () => true,
      () => false,
    );
  if (opening.how === 'hover') {
    await page.mouse.move(0, 0);
  } else {
    await page.keyboard.press('Escape');
    if (!(await until(OPEN_MS / 3))) {
      await page
        .locator(`[data-layout-open="${opening.n}"]`)
        .click({ force: true, timeout: OPEN_MS })
        .catch(() => {});
    }
    await page.evaluate(() => document.activeElement?.blur?.());
  }
  await until(OPEN_MS);
}

/**
 * Until the page is entered, perf_probe's rule (probeInstrument.mjs `entry.readyMs`): it says it is
 * ready (data-page-ready or data-scene-ready), no loader is on screen (PageLoading and StageLoader,
 * the live status regions), and its 3D scene ([data-quality]), if any, is ready; held for a second,
 * so a loading shell that already says ready is not measured as the page. true when entered, false
 * after `timeout` ms, 'lost' when a GPU context was lost (--gl auto only).
 */
async function waitReady(session, page, timeout) {
  const entered = (holdMs) => {
    const said = document.querySelector('[data-scene-ready="true"], [data-page-ready="true"]');
    const loading = document.querySelector('[role="status"][aria-live="polite"]');
    const scene = document.querySelector('[data-quality]');
    if (!said || loading || (scene && scene.getAttribute('data-scene-ready') !== 'true')) {
      window.__layoutEnteredSince = null;
      return false;
    }
    window.__layoutEnteredSince ??= performance.now();
    return performance.now() - window.__layoutEnteredSince >= holdMs;
  };
  const wait = () => page.waitForFunction(entered, 1000, { timeout, polling: 100 });
  try {
    return (await session.orLost(wait())) ? 'lost' : true;
  } catch (e) {
    if (e?.name === 'TimeoutError') return false;
    throw e;
  }
}

/** location.hash once it has not changed for a second (at most 10 s: then as it is). */
async function settledHash(page) {
  let hash = await page.evaluate(() => location.hash);
  let since = Date.now();
  for (const end = Date.now() + 10_000; Date.now() < end && Date.now() - since < 1000;) {
    await page.waitForTimeout(200);
    const now = await page.evaluate(() => location.hash);
    if (now !== hash) [hash, since] = [now, Date.now()];
  }
  return hash;
}

/** This program on the fixture site with `args`: its exit code and its output. */
function runOnFixture(args) {
  const argv = [import.meta.filename, '--gl', opt.gl, '--dist', join(FIXTURE, 'site'), ...args];
  return new Promise((done, fail) => {
    const child = spawn(process.execPath, argv, { stdio: ['ignore', 'pipe', 'inherit'] });
    let text = '';
    child.stdout.on('data', (b) => (text += b));
    child.on('error', fail);
    child.on('close', (c) => done({ code: c, stdout: text }));
  });
}

/** The findings a run wrote to `out`, or a problem when it wrote none. */
async function findingsIn(out, problems) {
  try {
    return JSON.parse(await readFile(out, 'utf8')).findings;
  } catch (e) {
    problems.push(`no findings file ${out}: ${String(e?.message ?? e)}`);
    return [];
  }
}

/**
 * The self-test: this program, as the gate runs it, on the fixture site; its findings (keys, and
 * messages with their px written as #, which follow the fonts), its per-page lines (the time to
 * ready written as #) and its summary line must be the expected file's. Then the page that never
 * says ready (expected.json `notReady`): loaded twice, not measured, the probe exiting 1, its
 * lines the expected file's.
 */
async function selfTest() {
  const expected = JSON.parse(await readFile(join(FIXTURE, 'expected.json'), 'utf8'));
  const dir = await mkdtemp(join(tmpdir(), 'layout-check-'));
  const out = join(dir, 'layout.json');
  const { code, stdout } = await runOnFixture([
    '--routes',
    expected.routes.join(','),
    '--widths',
    expected.widths.join(','),
    '--phone-routes',
    expected.phoneRoutes.join(','),
    '--settle-ms',
    '200',
    '--ready-ms',
    '20000',
    '--out',
    out,
  ]);
  const problems = [];
  if (code !== 0) problems.push(`the probe exited ${code}`);
  const got = await findingsIn(out, problems);
  const px = (m) => m.replace(/\d+/g, '#');
  const want = new Map(expected.findings.map((f) => [f.key, f.message]));
  const have = new Map(got.map((f) => [f.key, f]));
  for (const [key, message] of want) {
    const f = have.get(key);
    if (!f) problems.push(`not found: ${key}`);
    else if (px(f.message) !== px(message))
      problems.push(`${key}: message "${f.message}", expected "${message}"`);
    else if (f.id !== 'SITE-02' || f.check !== 'layout')
      problems.push(`${key}: id ${f.id}, check ${f.check}`);
  }
  for (const key of have.keys()) if (!want.has(key)) problems.push(`not expected: ${key}`);
  const timeless = (line) => line.replace(/ready in \d+\.\d s/, 'ready in # s');
  const lines = stdout.split('\n').map(timeless);
  for (const line of expected.lines)
    if (!lines.includes(timeless(line))) problems.push(`no line "${line}" in its output`);
  const never = expected.notReady;
  const neverOut = join(dir, 'not-ready.json');
  const late = await runOnFixture([
    '--routes',
    never.routes.join(','),
    '--widths',
    never.widths.join(','),
    '--settle-ms',
    '200',
    '--ready-ms',
    String(never.readyMs),
    '--out',
    neverOut,
  ]);
  if (late.code !== 1) problems.push(`the page never ready: the probe exited ${late.code}, not 1`);
  const measured = await findingsIn(neverOut, problems);
  if (measured.length) problems.push(`the page never ready: ${measured.length} finding(s)`);
  const lateLines = late.stdout.split('\n');
  for (const line of never.lines)
    if (!lateLines.includes(line)) problems.push(`no line "${line}" for the page never ready`);
  for (const p of problems) console.log(`  ${p}`);
  if (problems.length) console.log(`${stdout}${late.stdout}`.replace(/^/gm, '  | '));
  console.log(
    problems.length
      ? `check: FAILED (${problems.length} problem(s); its output above, ${dir})`
      : `check: OK (${want.size} planted finding(s) found, none on the clean page, the page never ready not measured)`,
  );
  return problems.length ? 1 : 0;
}
