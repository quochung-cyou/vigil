/**
 * Which screenshots to take and where in the recording to take them.
 * Pure (no I/O) so it can be unit-tested; tools/screenshot.mjs does the I/O.
 */

/**
 * @typedef {{ t: number, kind: string, severity: string }} EventLike
 * @typedef {{ events?: EventLike[], breathing?: { t: number }[], meta?: { durationS?: number } }} RecordingLike
 * @typedef {{
 *   name: string,
 *   route: string,
 *   query?: Record<string, string>,
 *   waitFor: string,
 *   settleMs: number,
 * }} Shot
 */

/** The first event of a kind, or null. */
export function firstEvent(recording, kind) {
  return recording?.events?.find((e) => e.kind === kind) ?? null;
}

/** Moments worth showing in the twin, derived from the recording's own events. */
export function keyMoments(recording) {
  const moments = [];
  const edge = firstEvent(recording, 'SittingOnBedEdge');
  const fall = firstEvent(recording, 'Fall');
  const aid = firstEvent(recording, 'RobotBroughtAid');
  if (edge) moments.push({ name: 'bed-edge', t: edge.t + 6 });
  if (aid) moments.push({ name: 'walker-delivered', t: aid.t + 4 });
  if (fall) moments.push({ name: 'fall-response', t: fall.t + 12 });
  return moments;
}

/** Build the full list of shots. `recording` may be null if the file is missing. */
export function buildShotPlan(recording) {
  const scene = '[data-scene-ready="true"]';
  const page = '[data-page-ready="true"]';
  const moments = keyMoments(recording);
  const fall = moments.find((m) => m.name === 'fall-response');
  const atFall = fall ? { t: fall.t.toFixed(1), paused: '1' } : { paused: '1' };
  // Physics: a few seconds into the first radar estimate, so the trace and spectrum are live.
  const firstBreath = recording?.breathing?.[0];
  const atBreath = firstBreath
    ? { t: (firstBreath.t + 5).toFixed(1), paused: '1' }
    : { paused: '1' };

  /** @type {Shot[]} */
  const shots = [
    { name: 'home', route: '/', waitFor: scene, settleMs: 2500 },
    ...moments.map((m) => ({
      name: `twin-${m.name}`,
      route: '/twin',
      query: { t: m.t.toFixed(1), paused: '1' },
      waitFor: scene,
      settleMs: 2500,
    })),
    {
      name: 'twin-bedside',
      route: '/twin',
      query: { ...atFall, view: 'bedside' },
      waitFor: scene,
      settleMs: 3000,
    },
    // /ward opens the care home (a redirect): wait for its building, the canvas's own marker.
    { name: 'ward', route: '/ward', query: atFall, waitFor: scene, settleMs: 1200 },
    {
      name: 'ward-room',
      route: '/ward',
      query: { room: 'resident-1' },
      waitFor: scene,
      settleMs: 2500,
    },
    { name: 'resident', route: '/resident', query: atFall, waitFor: page, settleMs: 1200 },
    { name: 'family', route: '/family', query: atFall, waitFor: page, settleMs: 1200 },
    // The System page loads its evidence before its stage: wait for the 3D, not the page shell.
    { name: 'system', route: '/system', waitFor: scene, settleMs: 3000 },
    // The System stage at each level: a device, its board, its chip (camera glide, lids lifting).
    ...[
      'room-node',
      'room-node/board',
      'room-node/soc',
      'ceiling-radar',
      'robot',
      'robot/board',
      'pendant',
    ].map((focus) => ({
      name: `system-${focus.replace('/', '-')}`,
      route: '/system',
      query: { focus },
      waitFor: scene,
      settleMs: 4000,
    })),
    { name: 'hardware', route: '/hardware', waitFor: page, settleMs: 2500 },
    { name: 'physics', route: '/physics', query: atBreath, waitFor: page, settleMs: 1200 },
    {
      name: 'perception',
      route: '/perception',
      waitFor: '[data-perception-headline]',
      settleMs: 3500,
    },
    // People drawn as their point-cloud body with the skeleton (scene/people/points).
    {
      name: 'points-twin',
      route: '/twin',
      // The robot is beside the resident after the fall: its follow view frames both up close.
      query: { ...atFall, view: 'robot-follow', body: 'points', skeleton: '1' },
      waitFor: scene,
      settleMs: 3000,
    },
    // The same at the overview distance: the dots' minimum size keeps the body a silhouette.
    {
      name: 'points-overview',
      route: '/twin',
      query: { ...atFall, view: 'overview', body: 'points' },
      waitFor: scene,
      settleMs: 3000,
    },
    {
      name: 'points-ward',
      route: '/ward',
      query: { ...atFall, body: 'points' },
      waitFor: scene,
      settleMs: 2500,
    },
  ];
  if (moments.length === 0) {
    shots.splice(1, 0, { name: 'twin', route: '/twin', waitFor: scene, settleMs: 2500 });
  }
  return shots;
}

/** Hash-router URL for a shot; captures always run in still mode (render loops stop once ready). */
export function shotUrl(baseUrl, shot) {
  const query = `?${new URLSearchParams({ ...shot.query, still: '1' }).toString()}`;
  const base = baseUrl.endsWith('/') ? baseUrl : `${baseUrl}/`;
  return `${base}#${shot.route}${query}`;
}

/** Keep only the named shots (comma-separated prefixes); all when the filter is empty. */
export function filterShots(shots, only) {
  const names = (only ?? '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  if (names.length === 0) return shots;
  return shots.filter((s) => names.some((n) => s.name === n || s.name.startsWith(`${n}-`)));
}

/**
 * Shots named on the command line, `name=/route?query` each (`--route`), for
 * states the plan does not list (a tenant's pages, a lens): each waits for its
 * page or its scene to say it is ready.
 * @param {string[]} specs
 * @returns {Shot[]}
 */
export function routeShots(specs) {
  return specs.map((spec) => {
    const eq = spec.indexOf('=');
    const name = eq > 0 ? spec.slice(0, eq) : '';
    const target = spec.slice(eq + 1);
    const q = target.indexOf('?');
    const route = q < 0 ? target : target.slice(0, q);
    if (!/^[\w.-]+$/.test(name) || !route.startsWith('/')) {
      throw new Error(
        `--route ${spec}: expected name=/route[?query] (name: letters, digits, . _ -)`,
      );
    }
    const query = Object.fromEntries(new URLSearchParams(q < 0 ? '' : target.slice(q + 1)));
    return {
      name,
      route,
      query,
      waitFor: '[data-page-ready="true"], [data-scene-ready="true"]',
      settleMs: 2500,
    };
  });
}
