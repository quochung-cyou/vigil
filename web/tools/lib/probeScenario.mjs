/**
 * Scripted sessions for tools/perf_probe.mjs: what a viewer does on the
 * twin, as data. Steady phases (plain playback) are judged strictly; the
 * others may hitch briefly but must never blank, lose the context or leak.
 *
 * Phase flags:
 *   steady       plain playback: frame pacing, no compiles, no GPU allocation
 *   allocFree    must create no GPU object and compile no shader (view and
 *                layer changes only switch visibility and uniforms)
 *   leakCheck    live GPU objects must not grow over the phase (a full loop,
 *                after every object has been drawn, hence uploaded, once)
 *   expectBlank  blank frames are expected (the forced context loss)
 *   pacing       false: frame pacing is not judged (recovery recompiles everything)
 *
 * Step fields (any combination, applied in this order):
 *   seekFraction  click the playback scrubber at this fraction of its width
 *   camera        click the camera preset with this label
 *   optional      the step's control may be absent (skipped, not reported missing)
 *   choose        click the radio (segmented-control option) with this label
 *   toggle        click the overlay-layer button with this label
 *   drag          { dx, dy } mouse drag over the scene (orbit)
 *   ensurePlaying press Play (any of PLAY_LABELS) if playback is paused
 *   loseContext   { holdMs } lose the scene's WebGL context (WEBGL_lose_context), restore after holdMs
 *   settleTier    { quietMs, maxMs } wait until the render tier (data-quality) has not
 *                 changed for quietMs (the adaptive step-down is done), at most maxMs
 *   wait          then wait this many ms
 */

/** Overlay-layer button labels in pages/twin/ViewControls.tsx. */
export const LAYER_LABELS = [
  'Object detections',
  'Sensors and LiDAR',
  'Alarm zones',
  'Robot path',
  'State labels',
  'Alarm pulses',
];

/** Camera preset labels in pages/twin/ViewControls.tsx (ending where the page starts). */
export const CAMERA_LABELS = ['Bedside', 'Robot', 'Camera', 'Overview'];

/**
 * Controls that exist only when the recording has measured point clouds
 * (pages/twin/ViewControls.tsx): visited when present, skipped otherwise
 * (`optional` steps).
 */
export const OPTIONAL_CAMERA_LABELS = ['Sensor'];
export const OPTIONAL_LAYER_LABELS = ['Measured point clouds'];

/** Body display options and the skeleton toggle (scene/people/points/BodyStyleControl.tsx). */
export const BODY_LABELS = ['Points', 'Mesh'];
export const SKELETON_LABEL = 'Skeleton overlay';
/** Pages that carry the body display control. */
export const BODY_ROUTES = ['/twin', '/ward', '/wing', '/resident'];

export function hasBodyControl(route = '') {
  const path = route.split('?')[0];
  return BODY_ROUTES.some((r) => path === r || path.startsWith(`${r}/`));
}

/**
 * Switching people between mesh and points and the skeleton on and off:
 * both styles stay mounted (their buffers uploaded at load), so this must
 * allocate and compile nothing. Ends where it started (mesh, no skeleton).
 */
export function bodyPhase() {
  return {
    name: 'body',
    steady: false,
    allocFree: true,
    steps: [
      { choose: 'Points', wait: 2500 },
      { toggle: SKELETON_LABEL, wait: 1500 },
      { choose: 'Mesh', wait: 1500 },
      { toggle: SKELETON_LABEL, wait: 800 },
      { choose: 'Points', wait: 1500 },
      { choose: 'Mesh', wait: 1500 },
    ],
  };
}

/** Play buttons `ensurePlaying` presses, whichever the page has: the replay bar's and the day bar's. */
export const PLAY_LABELS = ['Play (space)', 'Play the day'];

/** Default playback speed (data/store/playbackStore.ts). */
export const DEFAULT_SPEED = 4;
/** Steady time past one loop, so a loop phase surely crosses the loop point, ms [D]. */
export const LOOP_MARGIN_MS = 5000;

/**
 * Real time one loop of a recording takes at the default speed, plus the
 * margin: a 420 s recording at 4× loops every 105 s, so 110 s.
 */
export function loopCoverMs(durationS, speed = DEFAULT_SPEED) {
  return Math.ceil((durationS / speed) * 1000) + LOOP_MARGIN_MS;
}

/** A recording's duration in seconds: `meta.durationS`, else the last frame time plus one frame. */
export function recordingDurationS(recording) {
  const d = recording?.meta?.durationS;
  if (Number.isFinite(d) && d > 0) return d;
  const frames = recording?.frames ?? [];
  const last = frames[frames.length - 1]?.t;
  if (!Number.isFinite(last)) throw new Error('recording has neither meta.durationS nor frames');
  return last + 1 / (recording?.meta?.frameRateHz || 10);
}

/**
 * The PerformanceMonitor decides about every 2.5 s and may step down twice
 * (high, medium, low); 6 s without a change means it has settled.
 */
export const SETTLE_TIER = { settleTier: { quietMs: 6000, maxMs: 25000 } };

/**
 * The twin session. `loopMs` is one loop of the recording in real time
 * (`loopCoverMs`); `scale` stretches the plain-playback phases (0.5 = quick look).
 */
export function twinScenario(scale = 1, { loopMs } = {}) {
  if (!Number.isFinite(loopMs))
    throw new Error('twinScenario needs { loopMs } (loopCoverMs of the recording)');
  const ms = (x) => Math.round(x * scale);
  return [
    { name: 'warmup', steady: false, steps: [SETTLE_TIER] },
    { name: 'play-a', steady: true, steps: [{ wait: ms(20000) }] },
    {
      name: 'scrub',
      steady: false,
      steps: [0.15, 0.35, 0.6, 0.63, 0.66, 0.8, 0.95, 0.05].map((f) => ({
        seekFraction: f,
        wait: 700,
      })),
    },
    {
      name: 'views',
      steady: false,
      allocFree: true,
      // The sensor view before the last preset, so the session still ends on the overview.
      steps: [
        ...CAMERA_LABELS.slice(0, -1).map((camera) => ({ camera, wait: 2500 })),
        ...OPTIONAL_CAMERA_LABELS.map((camera) => ({ camera, optional: true, wait: 3500 })),
        ...CAMERA_LABELS.slice(-1).map((camera) => ({ camera, wait: 2500 })),
      ],
    },
    {
      name: 'layers',
      steady: false,
      allocFree: true,
      steps: [
        ...LAYER_LABELS.flatMap((toggle) => [
          { toggle, wait: 400 },
          { toggle, wait: 400 },
        ]),
        ...OPTIONAL_LAYER_LABELS.flatMap((toggle) => [
          { toggle, optional: true, wait: 400 },
          { toggle, optional: true, wait: 400 },
        ]),
      ],
    },
    bodyPhase(),
    {
      name: 'orbit',
      steady: false,
      steps: [320, -320, 200].map((dx) => ({ drag: { dx, dy: 40 }, wait: 800 })),
    },
    { name: 'settle', steady: false, steps: [{ ensurePlaying: true, wait: 3000 }] },
    // A full loop, so every object has appeared (and been uploaded) once.
    { name: 'play-b', steady: true, steps: [{ wait: ms(loopMs) }] },
    // A second full loop: nothing new to upload, so live GPU objects must stay flat.
    // (Only a full loop proves it: shortened quick looks, scale < 1, don't judge leaks.)
    { name: 'play-c', steady: true, leakCheck: scale >= 1, steps: [{ wait: ms(loopMs) }] },
    {
      name: 'context-loss',
      steady: false,
      expectBlank: true,
      steps: [{ loseContext: { holdMs: 1000 }, wait: 2000 }],
    },
    // After the browser restores the context the scene must draw again.
    { name: 'recovered', steady: false, pacing: false, steps: [{ wait: 3000 }] },
  ];
}

/** Warm-up and one steady phase only. */
export function quickScenario(scale = 1, opts = {}) {
  return twinScenario(scale, { loopMs: 0, ...opts }).filter(
    (p) => p.name === 'warmup' || p.name === 'play-a',
  );
}

/** Pages that follow the 24 h day clock (data/day/dayStore.ts: DAY_S at the default 600×). */
export const DAY_ROUTES = ['/', '/ward'];
export const DAY_S = 86400;
export const DAY_SPEED = 600;
/** Pages without playback (nothing loops): a minute of steady rendering per phase. */
export const STATIC_ROUTES = ['/system', '/hardware'];
export const STATIC_PHASE_MS = 60000;

/**
 * One loop of what a page plays, in real time: the day clock on day pages,
 * nothing on static pages, the night recording everywhere else.
 */
export function loopMsForRoute(route, nightDurationS) {
  const path = route.split('?')[0];
  if (DAY_ROUTES.includes(path)) return loopCoverMs(DAY_S, DAY_SPEED);
  if (STATIC_ROUTES.includes(path)) return STATIC_PHASE_MS;
  return loopCoverMs(nightDurationS);
}

/**
 * Any other 3D page: settle the render tier, one full loop of what the page
 * plays (every object drawn, hence uploaded, once), then a second full loop
 * that must also keep the live GPU objects flat. `loopMs`: loopMsForRoute.
 */
export function pageScenario(scale = 1, { loopMs, route } = {}) {
  if (!Number.isFinite(loopMs))
    throw new Error('pageScenario needs { loopMs } (loopMsForRoute of the page)');
  const ms = (x) => Math.round(x * scale);
  return [
    // Day pages start paused: press Play so the steady phases really play.
    { name: 'warmup', steady: false, steps: [SETTLE_TIER, { ensurePlaying: true, wait: 1000 }] },
    { name: 'play-a', steady: true, steps: [{ wait: ms(loopMs) }] },
    // Pages with people: switch the body display, then the leak loop covers both styles.
    ...(hasBodyControl(route) ? [bodyPhase()] : []),
    // Leaks are only judged over a full loop (scale >= 1); a shortened quick look can't tell.
    { name: 'play-b', steady: true, leakCheck: scale >= 1, steps: [{ wait: ms(loopMs) }] },
  ];
}

/** Settle time after an entry, ms [D]: lazy loads that follow ready, and a few seconds of playback. */
export const ENTRY_SETTLE_MS = 8000;

/**
 * Route entry only (`--scenario entry`): the entry is measured up to ready,
 * then one short phase lets what loads after ready arrive and shows what a
 * frame draws. Not judged for pacing (the entry limits are probeEntry.mjs's).
 */
export function entryScenario() {
  return [{ name: 'settle', steady: false, pacing: false, steps: [{ wait: ENTRY_SETTLE_MS }] }];
}

export const SCENARIOS = {
  full: twinScenario,
  quick: quickScenario,
  page: pageScenario,
  entry: entryScenario,
};

/** The scenario `--scenario auto` uses for a route: the full session on the twin, `page` elsewhere. */
export function scenarioForRoute(route) {
  return route.split('?')[0].startsWith('/twin') ? 'full' : 'page';
}

/** Total scripted time of a scenario, ms (context-loss holds included). */
export function scenarioMs(phases) {
  return phases.reduce(
    (sum, p) =>
      sum + p.steps.reduce((s, step) => s + (step.wait ?? 0) + (step.loseContext?.holdMs ?? 0), 0),
    0,
  );
}
