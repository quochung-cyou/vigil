#!/usr/bin/env node
/**
 * Walk the onboarding wizard as a first-time care-home manager, against a
 * local Vigil Cloud, and screenshot every screen: the Demo's rail, the
 * organisation switcher, signing up, the home, pairing the gateway with the
 * camera (Chromium's fake camera shows the gateway's real label QR code, so
 * the wizard's own scanner reads it), pairing by typed code and by the
 * sticker's link, then each later step. Never point it at production: it
 * registers an account and creates an organisation.
 *
 *   node tools/onboard_walkthrough.mjs --api http://127.0.0.1:8791 \
 *     --vigil-cloud <vigil_cloud binary> --db-url-file <file, mode 600> \
 *     --dist /abs/build --out /abs/shots
 *   node tools/onboard_walkthrough.mjs --check     self-test (no browser, no cloud)
 *
 * Each run registers its own devices with `vigil_cloud factory` against the
 * local cloud's database (the URL is read from the file, never put on a
 * command line or printed): a gateway, then a robot and a room node for
 * each of two apartments, with serials unique to the run.
 *
 *   --uplink <vigil-uplink binary>   run the real gateway uplink with the
 *       gateway's factory secret once it is paired, so it comes online;
 *   --sitelink <vigil-sitelink binary>   with --uplink: the gateway opens the
 *       site link, and Room 1's robot and room node run their own site-link
 *       process once paired, so they come online through the gateway;
 *   --sitemap <file>   a MAPPING lab SiteMap alone (scratch only), imported for
 *       Room 1: the map as it stands before the robot's replay arrives;
 *   --lab-run <dir> --lab-name <name>   a MAPPING lab run (scratch only:
 *       `vigil_map_run --out <dir>`): its SiteMap is imported for Room 1
 *       through the admin API, and its replay is served on the agreed C2
 *       read paths (`.../maps/{map}/replay[/name]`) by request routing in
 *       this harness, until the cloud serves them itself.
 *   --survey <json>   with --sitemap or --lab-run: the installer's survey of
 *       Room 1's room node, a SensorPlacementValue in the site-plan frame
 *       (`{"position":[x,y,z],"headingDeg":135,"toleranceCm":2,
 *       "surveyedBy":"Installer"}`), recorded as its SensorPlacement
 *       commissioning item in the mapping step, with Room 1's map in view
 *       (imported, the node claimed); the cloud places the camera on the map
 *       through the map's registration, and once the caption names it the
 *       step is shot again, with the camera's coverage drawn on the map, and
 *       the map close up; a second tab (so the later steps' views are not
 *       turned) shows the map from above, labels hidden, before the survey
 *       and after it, the same view.
 * Every shot first waits for the 3D stages on screen to be ready
 * (`data-scene-ready`) and logs how long each took from mounting; walkthrough.json
 * keeps that per shot, and every stage each tab mounted (`stageLog`).
 * Exits non-zero if a page throws, logs a console error, a step fails, or a
 * 3D stage is not ready within STAGE_READY_MS before its shot.
 */
import { mkdir, writeFile } from 'node:fs/promises';
import { execFileSync, spawn } from 'node:child_process';
import { readFileSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { createServer } from 'node:net';
import {
  pairingLink,
  parseFactory,
  parseSurvey,
  qrY4m,
  siteKeypair,
  stageWords,
  trackStages,
} from './lib/onboardWalk.mjs';
import { startPreview } from './lib/previewServer.mjs';
import { launchBrowser } from './lib/probeBrowser.mjs';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

const { values: args } = parseArgs({
  options: {
    check: { type: 'boolean', default: false },
    api: { type: 'string', default: '' },
    'vigil-cloud': { type: 'string', default: '' },
    'db-url-file': { type: 'string', default: '' },
    uplink: { type: 'string', default: '' },
    sitelink: { type: 'string', default: '' },
    sitemap: { type: 'string', default: '' },
    'lab-run': { type: 'string', default: '' },
    'lab-name': { type: 'string', default: '' },
    survey: { type: 'string', default: '' },
    dist: { type: 'string', default: 'dist' },
    out: { type: 'string', default: 'screenshots/onboarding' },
    gl: { type: 'string', default: 'swiftshader' },
    width: { type: 'string', default: '1440' },
    height: { type: 'string', default: '1000' },
    // Per action, ms: generous, as the 3D views render in software (SwiftShader) on a shared machine.
    timeout: { type: 'string', default: '90000' },
  },
});

const KINDS = ['Gateway', 'Robot', 'RoomNode', 'Robot', 'RoomNode'];
/**
 * Wheel steps the `--survey` top-down shots dolly in by (each about 5 % nearer
 * the view's centre, OrbitControls): 19 is about 2.7× the opening view, so
 * Room 1's room-node corner and the camera's footprint, between it and the
 * centre, fill the frame and the footprint's outline reads.
 */
const ABOVE_ZOOM_STEPS = 19;
/**
 * How long a 3D stage may take to become ready before its shot, ms: a fresh
 * canvas renders READY_AFTER_FRAMES (45) frames first, which SwiftShader on a
 * shared, loaded machine (load ~80 on 16 cores) can take tens of seconds to
 * do. A stage not ready by then is stuck, and fails the run.
 */
const STAGE_READY_MS = 180_000;

function fail(msg) {
  console.error(`onboard_walkthrough: ${msg}`);
  process.exit(1);
}

if (args.check) {
  const { parseFactory: p } = await import('./lib/onboardWalk.mjs');
  const got = p('serial  A-1\nclaim code  C\nlabel QR  vigil:claim?serial=A-1&code=C\n');
  if (got.length !== 1 || got[0].code !== 'C') fail('check: factory parsing');
  const survey = '{"position":[4.38,0.12,2.36],"headingDeg":135,"toleranceCm":2,"surveyedBy":"I"}';
  if (parseSurvey(survey).position[2] !== 2.36) fail('check: survey parsing');
  let refused = false;
  try {
    parseSurvey(survey.replace('headingDeg', 'heading'));
  } catch {
    refused = true;
  }
  if (!refused) fail('check: a survey with an unknown key is refused');
  const stuck = { label: 'Room 1', ready: false, ageS: 180, unready: 0, mounts: 2 };
  if (!/NOT ready 180\.0 s.*2 stages/.test(stageWords(stuck))) fail('check: stage words');
  console.log('check: OK');
  process.exit(0);
}
let survey = null;
if (args.survey) {
  if (!args.sitemap && !args['lab-run'])
    fail('--survey needs --sitemap or --lab-run: the camera is placed on Room 1’s robot map');
  try {
    survey = parseSurvey(args.survey);
  } catch (e) {
    fail(`--survey: ${e instanceof Error ? e.message : String(e)}`);
  }
}
if (!/^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?$/.test(args.api))
  fail('--api must be a local vigil_cloud (http://127.0.0.1:<port>); never production');
const dbFile = args['db-url-file'];
if (!dbFile || (statSync(dbFile).mode & 0o077) !== 0)
  fail('--db-url-file must be a file of mode 600');
const databaseUrl = readFileSync(dbFile, 'utf8').trim();
if (!/^postgres(ql)?:\/\/[^@]*@(127\.0\.0\.1|localhost)[:/]/.test(databaseUrl))
  fail('--db-url-file must name a local database; never production');
// Unique per run: the local cloud keeps earlier runs' accounts, organisations and claimed devices.
const stamp = Date.now().toString(36).toUpperCase();
const PREFIX = { Gateway: 'VGW', Robot: 'VRB', RoomNode: 'VRN' };
const [gateway, robot1, node1, robot2] = KINDS.map((kind, i) => {
  const serial = `${PREFIX[kind]}-W${stamp}${i}`;
  const out = execFileSync(
    args['vigil-cloud'],
    ['factory', '--serial', serial, '--kind', kind, '--model', `Vigil ${kind} (walkthrough)`],
    { env: { ...process.env, DATABASE_URL: databaseUrl }, encoding: 'utf8' },
  );
  const [label] = parseFactory(out);
  if (!label) fail(`vigil_cloud factory printed no label for ${serial}`);
  return { ...label, kind };
});

const outDir = resolve(args.out);
await mkdir(outDir, { recursive: true });
const server = await startPreview(root, 0, args.dist, { '/api': args.api, '/device': args.api });
const origin = new URL(server.url).origin;
const camera = join(outDir, 'gateway-label.y4m');
await writeFile(camera, qrY4m(pairingLink(origin, gateway)));
const { browser, renderer } = await launchBrowser(args.gl, [
  '--use-fake-device-for-media-stream',
  '--use-fake-ui-for-media-stream',
  `--use-file-for-fake-video-capture=${camera}`,
]);
const context = await browser.newContext({
  viewport: { width: Number(args.width), height: Number(args.height) },
  deviceScaleFactor: 1,
  permissions: ['camera'],
});
// Every page keeps a record of its 3D stages' readiness (stagesReady reads it before each shot).
await context.addInitScript(trackStages);
const problems = [];
/** A page of the walkthrough: its errors are the run's problems. */
async function newPage() {
  const p = await context.newPage();
  p.setDefaultTimeout(Number(args.timeout));
  p.on('pageerror', (e) => problems.push(`page error: ${e.message}`));
  p.on('console', (m) => {
    // A robot's run not sent yet is the cloud's 404 `no_replay` (C2): expected, not a fault.
    if (m.type() === 'error' && !/\/maps\/[^/]+\/replay/.test(m.location().url ?? ''))
      problems.push(`console: ${m.text()}`);
  });
  return p;
}
const page = await newPage();
const shots = [];
let uplink = null;
const devices = [];
/** A free loopback port (the gateway's site-link listener). */
const freePort = () =>
  new Promise((done) => {
    const srv = createServer().listen(0, '127.0.0.1', () => {
      const { port } = srv.address();
      srv.close(() => done(port));
    });
  });
const site = args.sitelink
  ? { port: await freePort(), gateway: siteKeypair(), robot: siteKeypair(), node: siteKeypair() }
  : null;
/**
 * Wait until every 3D stage on `p` (SceneCanvas's wrapper) carries
 * `data-scene-ready="true"` (SceneReady: READY_AFTER_FRAMES frames rendered),
 * at most STAGE_READY_MS, then log each stage's readiness for the shot
 * `name` (lib/onboardWalk.mjs `trackStages`, `stageWords`). A stage not
 * ready by then is a problem of the run, as a console error is: its shot
 * would show the stage loader. Returns what was read, for walkthrough.json.
 */
async function stagesReady(p, name) {
  const started = Date.now();
  const ready = await p
    .waitForFunction(
      () =>
        [...globalThis.document.querySelectorAll('[data-quality]')].every(
          (el) => el.getAttribute('data-scene-ready') === 'true',
        ),
      null,
      { timeout: STAGE_READY_MS, polling: 250 },
    )
    .then(
      () => true,
      () => false,
    );
  const waitedS = (Date.now() - started) / 1000;
  const stages = await p.evaluate(() => {
    const log = globalThis.__walkStages;
    const now = performance.now();
    return [...globalThis.document.querySelectorAll('[data-quality]')].map((el) => {
      const r = log?.of(el) ?? null;
      const label = el.getAttribute('aria-label') ?? '';
      const readyAfterMs = r && r.readyAt !== null ? r.readyAt - r.mountedAt : null;
      return {
        label,
        ready: el.getAttribute('data-scene-ready') === 'true',
        readyAfterS: readyAfterMs === null ? null : readyAfterMs / 1000,
        fps: readyAfterMs ? ((r.framesAtReady - r.framesAtMount) * 1000) / readyAfterMs : null,
        ageS: r ? (now - r.mountedAt) / 1000 : null,
        unready: r?.unready ?? 0,
        mounts: log ? log.stages.filter((s) => s.label === label).length : 0,
        contextLost: el.getAttribute('data-context-lost') === 'true',
      };
    });
  });
  for (const s of stages) console.log(`  stage before ${name}: ${stageWords(s)}`);
  if (stages.length) console.log(`  (waited ${waitedS.toFixed(1)} s for the stage before ${name})`);
  if (!ready)
    problems.push(
      `3D stage not ready within ${STAGE_READY_MS / 1000} s before shot ${name}: ${stages
        .filter((s) => !s.ready)
        .map(stageWords)
        .join(' | ')}`,
    );
  return { waitedS, stages };
}

/** Every 3D stage a page mounted, in order (`trackStages`; times in ms since the page loaded), for walkthrough.json. */
const stageLog = [];
const stageRecords = (p) => p.evaluate(() => globalThis.__walkStages?.stages ?? []).catch(() => []);

/** Screenshot the whole page, or only `of` (a locator) for a close-up at its own pixels. */
async function shot(name, what, of = null) {
  await page.waitForTimeout(600);
  const file = join(outDir, `${String(shots.length + 1).padStart(2, '0')}-${name}.png`);
  const ready = await stagesReady(of ? of.page() : page, name);
  // A software-rendered 3D view on a loaded machine can take minutes to give a frame.
  const timeout = 3 * Number(args.timeout);
  await (of
    ? of.screenshot({ path: file, timeout })
    : page.screenshot({ path: file, fullPage: true, timeout }));
  shots.push({ file, what, ...ready });
  console.log(`shot ${file}: ${what}`);
}
const go = (hash) => page.goto(`${server.url}#${hash}`, { waitUntil: 'load' });
const text = (t, timeout = Number(args.timeout)) =>
  page.getByText(t, { exact: false }).first().waitFor({ timeout });
// Exact names (a string) or a pattern: the progress bar's buttons hold words like "Add apartments first".
const button = (name) =>
  page.getByRole('button', { name, exact: typeof name === 'string' }).first();

try {
  // The Demo: its rail has no onboarding; the page says so.
  await go('/t/demo/onboarding');
  await text('The Demo home is already set up');
  await shot(
    'demo-onboarding',
    'The Demo selected: rail shows the Demo home and Inside pages; onboarding is not offered',
  );
  await page.getByRole('button', { name: /Organisation: / }).click();
  // The switcher offers sign-in once the page has found Vigil Cloud (its probe can be slow under load).
  await page
    .getByText(/Sign in to your organisation|Vigil Cloud is not reachable/)
    .first()
    .waitFor();
  await shot('org-switcher', 'The organisation switcher at the top of the rail');
  await page.keyboard.press('Escape');

  // A new manager signs up and creates the organisation.
  await go('/tenants');
  // The page probes Vigil Cloud once (4 s); on a loaded machine that can miss, so look again.
  for (let i = 0; i < 4; i++) {
    const either = page
      .getByText(/New here\? Create an account|Vigil Cloud is not reachable/)
      .first();
    await either.waitFor();
    if (!(await page.getByText('Vigil Cloud is not reachable').count())) break;
    await page.reload({ waitUntil: 'load' });
  }
  await button('New here? Create an account').click();
  const email = `manager-${stamp.toLowerCase()}@walkthrough.test`;
  await page.getByLabel('Your name, as colleagues see it').fill('Maria Jensen');
  await page.getByLabel('E-mail').fill(email);
  await page.getByLabel(/Password/).fill('correct horse battery staple');
  await button('Create account').click();
  await text('New organisation');
  await page.getByLabel('Name', { exact: true }).fill(`Rosewood Care ${stamp}`);
  await button('Create and onboard').click();
  await text('What is your care home called?');
  await shot('1-home-name', 'Step 1: the home’s name and time zone');

  await page.getByLabel('Name of the home').fill('Rosewood House');
  await page.getByLabel('Address').fill('12 Rose Lane, Aarhus');
  await button('Create the home').click();
  await text('First, a wing or floor');
  await page.getByLabel('Its name').fill('Ground floor');
  await button('Add').click();
  await text('How many apartments to add');
  await page.getByLabel('How many apartments to add').fill('2');
  await button(/^Add these 2 apartments to/).click();
  await text('Room 2');
  await shot('1-home-done', 'Step 1: a wing with two apartments; the home appears in 3D');

  // Step 2: the gateway by camera, the first robot and room node by typed code.
  await button('Done: connect the devices').click();
  await text('Connect the gateway');
  await shot('2-devices', 'Step 2: the devices each place needs');
  await button('Connect the gateway').click();
  await button('Scan the sticker').click();
  await text(`Waiting for ${gateway.serial}`);
  await shot(
    '2-gateway-scanned',
    'The gateway paired from its QR code, read by the camera; waiting for its first message',
  );

  if (args.uplink) {
    // The gateway's own process, with its factory secret: bootstrap, then its heartbeat (vigil-uplink).
    const dir = join(outDir, 'gateway');
    await mkdir(dir, { recursive: true });
    const secretFile = join(dir, 'factory-secret');
    await writeFile(secretFile, `${gateway.secret}\n`, { mode: 0o600 });
    const siteArgs = [];
    if (site) {
      const key = join(dir, 'site.key');
      const allow = join(dir, 'site.allow');
      await writeFile(key, `${site.gateway.private}\n`, { mode: 0o600 });
      await writeFile(
        allow,
        `${robot1.serial} ${site.robot.public}\n${node1.serial} ${site.node.public}\n`,
      );
      siteArgs.push(
        '--site-listen',
        `127.0.0.1:${site.port}`,
        '--site-key',
        key,
        '--site-allow',
        allow,
      );
    }
    uplink = spawn(
      args.uplink,
      [
        ...siteArgs,
        '--cloud',
        args.api,
        '--serial',
        gateway.serial,
        '--factory-secret-file',
        secretFile,
        '--dir',
        join(dir, 'state'),
      ],
      { stdio: 'ignore' },
    );
    await text(`Connected · ${gateway.serial}`);
    await shot(
      '2-gateway-connected',
      'The real gateway uplink bootstrapped and sent its heartbeat: “Connected”',
    );
  }
  for (const d of [robot1, node1]) {
    const name = d.kind === 'Robot' ? 'Connect the robot' : 'Connect the room sensor';
    await button(name).click();
    await button('Type the code instead').click();
    await page.getByLabel(/Serial/).fill(d.serial);
    await page.getByLabel(/Pairing code/).fill(d.code);
    await button('Pair this device').click();
    await text(`Waiting for ${d.serial}`);
  }
  if (site) {
    // Room 1's robot and room node, each its own site-link process with its own key.
    for (const [d, key] of [
      [robot1, site.robot],
      [node1, site.node],
    ]) {
      const dir = join(outDir, d.serial);
      await mkdir(dir, { recursive: true });
      const keyFile = join(dir, 'site.key');
      await writeFile(keyFile, `${key.private}\n`, { mode: 0o600 });
      devices.push(
        spawn(
          args.sitelink,
          [
            '--serial',
            d.serial,
            '--key',
            keyFile,
            '--gateway',
            `127.0.0.1:${site.port}`,
            '--gateway-public',
            site.gateway.public,
            '--dir',
            join(dir, 'state'),
          ],
          { stdio: 'ignore' },
        ),
      );
    }
    await text(`Connected · ${robot1.serial}`);
    await text(`Connected · ${node1.serial}`);
    await shot(
      '2-room1-connected',
      'Room 1’s robot and room sensor came online through the gateway (site link)',
    );
  }
  await shot(
    '2-room1-typed',
    'Room 1’s robot and room sensor paired by typed code, waiting to come online',
  );

  // The second robot by its sticker's link, as a phone camera opens it.
  await page.goto(pairingLink(server.url, robot2), { waitUntil: 'load' });
  await text('Which apartment is it for?');
  await shot('2-pair-link', 'A robot sticker opened as a link: the wizard asks which apartment');
  await page.getByRole('radio', { name: 'Room 2' }).click();
  await button('Pair it').click();
  await text(`Waiting for ${robot2.serial}`);

  if (args['lab-run']) await useLabRun();
  else if (args.sitemap) await importSiteMap(readFileSync(args.sitemap, 'utf8'));

  for (const [step, wait, what] of [
    ['map', 'The robot maps each apartment', 'Step 3: each robot’s mapping, followed live'],
    ['review', 'Check the map', 'Step 4: checking the map’s care zones'],
    ['residents', 'Residents and their care', 'Step 5: residents'],
    ['staff', 'Your staff', 'Step 6: staff and their roles'],
    ['live', 'Go live', 'Step 7: what each apartment still needs'],
  ]) {
    await page
      .getByRole('button', {
        name: new RegExp(
          `^(Step \\d+)?\\s*${step === 'map' ? 'Mapping' : step === 'review' ? 'Check map' : step === 'live' ? 'Go live' : step[0].toUpperCase() + step.slice(1)}`,
          'i',
        ),
      })
      .first()
      .click();
    await text(wait);
    if (step === 'map' && args.sitemap && !args['lab-run']) {
      await text('What the robot found in Room 1');
      await page.waitForTimeout(4000);
      await shot(
        '3-map-room1',
        'Step 3: Room 1 in 3D from its robot’s map, objects as models, unsure ones amber',
      );
    }
    if (step === 'map' && args['lab-run']) {
      await text('What the robot found in Room 1');
      const scrub = page.getByLabel('Time in the mapping run');
      await scrub.waitFor();
      const end = Number(await scrub.getAttribute('max'));
      await button('Pause').click();
      for (const [at, name, what] of [
        [0.2, '3-run-early', 'The robot sets off: its path, its first laser and camera points'],
        [0.6, '3-run-middle', 'Points accumulate and the surface grows as it explores'],
        [
          1,
          '3-run-end',
          'The run classified: rooms named, objects turned into models, unsure ones amber',
        ],
      ]) {
        await scrub.evaluate((el, t) => {
          el.value = String(t);
          el.dispatchEvent(new Event('input', { bubbles: true }));
        }, at * end);
        await page.waitForTimeout(2500);
        await shot(name, what);
      }
    }
    if (step === 'map' && survey) await surveyInView();
    if (step === 'review' && (args['lab-run'] || args.sitemap)) {
      const unsure = page.getByRole('button', { name: /\?$/ }).first();
      if (await unsure.count()) await unsure.click();
    }
    if (step === 'residents') {
      await button('Add the resident').click();
      await page.getByLabel('What do staff call them?').fill('Ann');
      await page.getByRole('radio', { name: 'Yes' }).click();
      await page.getByRole('radio', { name: 'High' }).click();
      await button('Save Ann').click();
      await text('fall risk high');
      await button('Enter the care plan').click();
      await page.getByLabel('Usually goes to bed at').fill('21:30');
      await page.getByLabel('Usually gets up at').fill('07:00');
      await page.getByRole('radio', { name: '20 min' }).click();
      // The door rule's question by its stable name (Choices `id`), not its words.
      await page.locator('[data-choice="door-rule"]').getByRole('radio', { name: 'Yes' }).click();
      await page.getByLabel('They may wander').check();
      await page.getByLabel('Which care plan is this from?').fill('Care plan of 12 November 2026');
      await page
        .getByRole('radiogroup', { name: 'Care monitoring' })
        .getByRole('radio', { name: 'Yes' })
        .click();
      await page
        .getByRole('radiogroup', { name: 'Camera in an emergency' })
        .getByRole('radio', { name: 'Yes' })
        .click();
      await page
        .getByRole('radiogroup', { name: 'Product improvement' })
        .getByRole('radio', { name: 'No' })
        .click();
      await page.getByLabel('Who gave consent').fill('Ann');
      await page.getByLabel('The signed form').fill('Consent form CF-0042');
      await shot('5-care-plan', 'Step 5: Ann’s care plan and consent, in plain words');
      await button('Save Ann’s care plan').click();
      await text('night 21:30–07:00');
      await text('saved, not yet applied on the room sensor');
      await page.getByLabel('Who fitted it').fill('Maria Jensen');
      await button('The hitch is fitted').click();
      await text('Walker hitch fitted by Maria Jensen');
    }
    if (step === 'staff') {
      await page.getByLabel('Their e-mail').fill(`carer-${stamp.toLowerCase()}@walkthrough.test`);
      await page.getByRole('radio', { name: 'Carer' }).click();
      await button('Make the invitation').click();
      await text('is ready. Send them this link');
      await shot('6-invite-link', 'Step 6: a carer invited; the sign-in link to copy or e-mail');
      const link = await page.getByLabel('Invitation link').inputValue();
      // The carer opens the link on their own phone: a fresh browser, not signed in.
      const carer = await (
        await browser.newContext({ viewport: { width: 420, height: 900 } })
      ).newPage();
      carer.setDefaultTimeout(Number(args.timeout));
      await carer.goto(link.replace(/^https?:\/\/[^/]+\//, server.url), { waitUntil: 'load' });
      await carer.getByText('You are invited as a carer').waitFor();
      await carer.screenshot({
        path: join(outDir, `${String(shots.length + 1).padStart(2, '0')}-6-invite-opened.png`),
        fullPage: true,
      });
      shots.push({ file: '6-invite-opened', what: 'The carer opens the link on their phone' });
      await carer.getByLabel('Your name, as colleagues see it').fill('Jonas Berg');
      await carer.getByLabel('Choose a password').fill('night shift lantern blue');
      await carer.getByRole('button', { name: /^Join / }).click();
      await carer.waitForURL(/#\/t\/[^/]+\/staff/);
      await carer.waitForTimeout(1500);
      await carer.screenshot({
        path: join(outDir, `${String(shots.length + 1).padStart(2, '0')}-6-carer-joined.png`),
        fullPage: true,
      });
      shots.push({ file: '6-carer-joined', what: 'Joined as a carer: the staff app opens' });
      await carer.close();
      await page.reload({ waitUntil: 'load' });
      await text('Jonas Berg');
    }
    await shot(step, what);
  }
} catch (e) {
  problems.push(
    `step failed at ${page.url()}: ${e instanceof Error ? e.message.split('\n')[0] : String(e)}`,
  );
  await page
    .screenshot({ path: join(outDir, 'failed.png'), fullPage: true })
    .catch(() => undefined);
} finally {
  stageLog.push({ tab: 'walkthrough', stages: await stageRecords(page) });
  await writeFile(
    join(outDir, 'walkthrough.json'),
    JSON.stringify({ renderer, shots, problems, stageLog }, null, 2),
  );
  uplink?.kill();
  devices.forEach((d) => d.kill());
  await browser.close();
  await server.close();
}
/** Import the lab run's SiteMap for Room 1 (admin API) and serve its replay on the C2 read paths. */
async function useLabRun() {
  const dir = args['lab-run'];
  const name = args['lab-name'];
  const manifest = readFileSync(join(dir, `${name}.json`));
  const sitemap = readFileSync(join(dir, `${name}_sitemap.json`), 'utf8');
  const files = new Map([
    [JSON.parse(manifest.toString('utf8')).payload, readFileSync(join(dir, `${name}.bin`))],
  ]);
  const mesh = JSON.parse(sitemap).mesh;
  if (mesh) files.set(mesh.file, readFileSync(join(dir, mesh.file)));
  await page.route(/\/api\/v1\/t\/[^/]+\/maps\/[^/]+\/replay(\/[^/?]+)?$/, (route) => {
    const file = /\/replay\/([^/?]+)$/.exec(route.request().url())?.[1];
    if (!file)
      return route.fulfill({ status: 200, contentType: 'application/json', body: manifest });
    const bytes = files.get(decodeURIComponent(file));
    return bytes
      ? route.fulfill({ status: 200, contentType: 'application/octet-stream', body: bytes })
      : route.fulfill({
          status: 404,
          contentType: 'application/json',
          body: '{"error":"no_replay"}',
        });
  });
  await importSiteMap(sitemap);
}

/** Import a SiteMap document for Room 1 through the admin API (as the signed-in manager). */
async function importSiteMap(sitemap) {
  const ok = await page.evaluate(async (document) => {
    const token = globalThis.localStorage.getItem('vigil.session.v1');
    const slug = globalThis.location.hash.split('/')[2];
    const auth = { authorization: `Bearer ${token}` };
    const t = await (await fetch(`/api/v1/t/${slug}`, { headers: auth })).json();
    const apt = t.sites[0].units[0].apartments.find((a) => a.label === 'Room 1');
    const res = await fetch(`/api/v1/t/${slug}/apartments/${apt.id}/maps`, {
      method: 'POST',
      headers: { ...auth, 'content-type': 'application/json' },
      body: JSON.stringify({ format: 'vigil-sitemap/1', document }),
    });
    return res.ok ? null : `${res.status} ${await res.text()}`;
  }, sitemap);
  if (ok) throw new Error(`importing the lab SiteMap: ${ok}`);
}

/** The step's 3D map with its caption (the ApartmentMap figure). */
function mapFigure(p) {
  return p
    .locator('figure')
    .filter({ has: p.locator('canvas') })
    .first();
}

/**
 * The survey recorded with Room 1's map in view, and the camera's coverage
 * shot as it arrives (through the change feed): on the step's page, as it
 * stands and close up; and, in a second tab of the same session (so the
 * later steps' views are not turned), from above with the labels hidden,
 * the same view before and after the survey, so what the coverage adds is
 * told apart from the map. The labels are the layer over the canvas (each
 * sets its own visibility, so the layer is taken out of the layout); the
 * view is dragged to the rig's steepest and dollied in (`ABOVE_ZOOM_STEPS`),
 * from the stage's empty left edge.
 */
async function surveyInView() {
  const look = await newPage();
  try {
    await look.goto(page.url(), { waitUntil: 'load' });
    await look.getByText('as its robot mapped it', { exact: false }).first().waitFor();
    const figure = mapFigure(look);
    const canvas = figure.locator('canvas').first();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('the map’s canvas has no box');
    await look.waitForTimeout(4000);
    await canvas.evaluate((c) => {
      for (const el of c.parentElement?.children ?? []) if (el !== c) el.style.display = 'none';
    });
    // Dragging down turns the orbit towards the top, clamped at the rig's steepest.
    const x = box.x + box.width * 0.06;
    await look.mouse.move(x, box.y + box.height * 0.1);
    await look.mouse.down();
    await look.mouse.move(x, box.y + box.height * 0.9, { steps: 24 });
    await look.mouse.up();
    await look.mouse.move(x, box.y + box.height * 0.5);
    for (let i = 0; i < ABOVE_ZOOM_STEPS; i++) {
      await look.mouse.wheel(0, -120);
      await look.waitForTimeout(200);
    }
    await look.waitForTimeout(4000);
    await shot(
      '3-room1-above-before',
      'Room 1’s map from above, close up, labels hidden: before the survey',
      figure,
    );

    await recordSurvey(node1.serial, survey);
    // The caption names the camera once the map version carries it (MapVersionView.sensors).
    const caption = `${node1.serial}, placed by`;
    await text(caption);
    await page.waitForTimeout(4000);
    await shot(
      '3-coverage-room1',
      'Step 3: Room 1’s room node camera placed from its survey: tinted where it sees the floor or furniture, grey where a wall or furniture hides it',
    );
    await shot(
      '3-coverage-room1-map',
      'Close-up of Room 1’s 3D map with the camera’s coverage, and its caption',
      mapFigure(page),
    );
    await look.getByText(caption, { exact: false }).first().waitFor();
    await look.waitForTimeout(4000);
    await shot(
      '3-room1-above-after',
      'The same view once the survey is recorded: the camera’s footprint on the floor and furniture tops',
      figure,
    );
  } finally {
    stageLog.push({ tab: 'map from above', stages: await stageRecords(look) });
    await look.close();
  }
}

/**
 * Record the installer's survey of Room 1's room node: its SensorPlacement
 * commissioning item (as the signed-in admin), then check that the cloud
 * placed its camera on Room 1's map, and log where, in the map's frame.
 */
async function recordSurvey(serial, value) {
  const got = await page.evaluate(
    async ({ serial, value }) => {
      const token = globalThis.localStorage.getItem('vigil.session.v1');
      const slug = globalThis.location.hash.split('/')[2];
      const auth = { authorization: `Bearer ${token}` };
      const room1 = async () =>
        (
          await (await fetch(`/api/v1/t/${slug}`, { headers: auth })).json()
        ).sites[0].units[0].apartments.find((a) => a.label === 'Room 1');
      const apt = await room1();
      const devices = await (await fetch(`/api/v1/t/${slug}/devices`, { headers: auth })).json();
      const node = devices.find((d) => d.serial === serial);
      if (!node) return { error: `${serial} is not in the organisation` };
      if (node.apartmentId !== apt.id) return { error: `${serial} is not Room 1’s` };
      const res = await fetch(`/api/v1/t/${slug}/sites/${node.siteId}/commissioning`, {
        method: 'POST',
        headers: { ...auth, 'content-type': 'application/json' },
        body: JSON.stringify({ category: 'SensorPlacement', scopeId: node.id, value }),
      });
      if (!res.ok) return { error: `${res.status} ${await res.text()}` };
      const now = await room1();
      const version = now.draftMap ?? now.map;
      const camera = version?.sensors.find((s) => s.deviceId === serial);
      return camera
        ? { camera }
        : { error: 'recorded, but the cloud placed no camera on Room 1’s map (is it registered?)' };
    },
    { serial, value: JSON.stringify(value) },
  );
  if (got.error) throw new Error(`recording the survey of ${serial}: ${got.error}`);
  const at = (v) => `[${v.map((c) => c.toFixed(3)).join(', ')}]`;
  console.log(
    `survey: ${got.camera.sensorId} on Room 1’s map at ${at(got.camera.position)}, axis ${at(got.camera.axis)} (map frame; ${got.camera.method})`,
  );
}

if (problems.length) {
  for (const p of problems) console.error(`  ${p}`);
  fail(`${problems.length} problem(s); see ${join(outDir, 'walkthrough.json')}`);
}
console.log(`onboard_walkthrough: ${shots.length} screens in ${outDir}`);
