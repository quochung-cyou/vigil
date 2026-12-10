import { describe, expect, it } from 'vitest';
import {
  BODY_LABELS,
  CAMERA_LABELS,
  DEFAULT_SPEED,
  hasBodyControl,
  OPTIONAL_CAMERA_LABELS,
  OPTIONAL_LAYER_LABELS,
  SKELETON_LABEL,
  LAYER_LABELS,
  LOOP_MARGIN_MS,
  DAY_ROUTES,
  DAY_S,
  DAY_SPEED,
  loopCoverMs,
  loopMsForRoute,
  pageScenario,
  PLAY_LABELS,
  quickScenario,
  recordingDurationS,
  scenarioForRoute,
  scenarioMs,
  SETTLE_TIER,
  twinScenario,
} from './probeScenario.mjs';
import { readSiteRecording } from './siteRecording.mjs';

describe('loop length', () => {
  it('covers one loop of the recording at the default speed, plus a margin', () => {
    // A 420 s recording at 4× loops every 105 s.
    expect(DEFAULT_SPEED).toBe(4);
    expect(loopCoverMs(420)).toBe(105000 + LOOP_MARGIN_MS);
    expect(loopCoverMs(420, 16)).toBe(26250 + LOOP_MARGIN_MS);
  });

  it('reads the duration from meta, else from the last frame', () => {
    expect(recordingDurationS({ meta: { durationS: 420 } })).toBe(420);
    const frames = [{ t: 0 }, { t: 419.9 }];
    expect(recordingDurationS({ meta: { frameRateHz: 10 }, frames })).toBeCloseTo(420, 9);
    expect(() => recordingDurationS({})).toThrow();
  });

  it('matches the recording the site ships', async () => {
    const recording = await readSiteRecording();
    const last = recording.frames[recording.frames.length - 1].t;
    expect(recordingDurationS(recording)).toBeGreaterThan(last);
  });
});

describe('twinScenario', () => {
  const loopMs = loopCoverMs(420);
  const phases = twinScenario(1, { loopMs });

  it('needs the loop length', () => {
    expect(() => twinScenario()).toThrow(/loopMs/);
  });

  it('plays steadily before the interactions and for two full loops after them', () => {
    const steady = phases.filter((p) => p.steady).map((p) => p.name);
    expect(steady).toEqual(['play-a', 'play-b', 'play-c']);
    for (const name of ['play-b', 'play-c']) {
      expect(scenarioMs([phases.find((p) => p.name === name)])).toBe(loopMs);
    }
  });

  it('checks leaks only on the second loop, after everything was drawn once', () => {
    const leak = phases.filter((p) => p.leakCheck).map((p) => p.name);
    expect(leak).toEqual(['play-c']);
    const i = phases.findIndex((p) => p.name === 'play-c');
    expect(phases[i - 1].name).toBe('play-b');
  });

  it('requires view, layer and body-style changes to allocate nothing', () => {
    const free = phases.filter((p) => p.allocFree).map((p) => p.name);
    expect(free).toEqual(['views', 'layers', 'body']);
  });

  it('switches the body display both ways and ends as it started (mesh, no skeleton)', () => {
    const steps = phases.find((p) => p.name === 'body').steps;
    const chosen = steps.filter((s) => s.choose).map((s) => s.choose);
    expect(new Set(chosen)).toEqual(new Set(BODY_LABELS));
    expect(chosen[chosen.length - 1]).toBe('Mesh');
    expect(steps.filter((s) => s.toggle === SKELETON_LABEL).length % 2).toBe(0);
  });

  it('ends with a forced context loss and a recovery the scene must pass', () => {
    const names = phases.map((p) => p.name);
    expect(names.slice(-2)).toEqual(['context-loss', 'recovered']);
    const loss = phases[phases.length - 2];
    expect(loss.expectBlank).toBe(true);
    expect(loss.steps[0].loseContext.holdMs).toBeGreaterThan(0);
    expect(phases[phases.length - 1].expectBlank).toBeUndefined();
  });

  it('toggles every layer an even number of times, so the end state equals the start', () => {
    const toggles = phases
      .flatMap((p) => p.steps)
      .filter((s) => s.toggle)
      .map((s) => s.toggle);
    for (const label of LAYER_LABELS) expect(toggles.filter((t) => t === label).length % 2).toBe(0);
  });

  it('visits every camera preset and returns to the overview', () => {
    const cams = phases
      .flatMap((p) => p.steps)
      .filter((s) => s.camera)
      .map((s) => s.camera);
    expect(new Set(cams)).toEqual(new Set([...CAMERA_LABELS, ...OPTIONAL_CAMERA_LABELS]));
    expect(cams).toContain('Camera');
    expect(cams[cams.length - 1]).toBe('Overview');
  });

  it('marks the controls that exist only with measured clouds as optional', () => {
    const steps = phases.flatMap((p) => p.steps);
    for (const label of [...OPTIONAL_CAMERA_LABELS, ...OPTIONAL_LAYER_LABELS]) {
      const uses = steps.filter((s) => s.camera === label || s.toggle === label);
      expect(uses.length).toBeGreaterThan(0);
      expect(uses.every((s) => s.optional === true)).toBe(true);
    }
    expect(steps.filter((s) => s.toggle === OPTIONAL_LAYER_LABELS[0]).length % 2).toBe(0);
  });

  it('resumes playback before the last steady phase', () => {
    const i = phases.findIndex((p) => p.name === 'play-b');
    expect(phases[i - 1].steps.some((s) => s.ensurePlaying)).toBe(true);
  });

  it('scales only the plain-playback phases', () => {
    const half = twinScenario(0.5, { loopMs });
    const playA = (ps) => scenarioMs([ps.find((p) => p.name === 'play-a')]);
    expect(playA(half)).toBe(playA(phases) / 2);
    const scrub = (ps) => scenarioMs([ps.find((p) => p.name === 'scrub')]);
    expect(scrub(half)).toBe(scrub(phases));
  });

  it('judges leaks only when its loop phases are full loops (scale >= 1)', () => {
    expect(phases.filter((p) => p.leakCheck).map((p) => p.name)).toEqual(['play-c']);
    expect(twinScenario(0.5, { loopMs }).some((p) => p.leakCheck)).toBe(false);
    expect(pageScenario(0.25, { loopMs }).some((p) => p.leakCheck)).toBe(false);
    expect(pageScenario(1, { loopMs }).some((p) => p.leakCheck)).toBe(true);
  });
});

describe('pageScenario body display', () => {
  const loopMs = loopCoverMs(420);
  it('switches the body display on pages with people, before the leak loop', () => {
    for (const route of ['/ward', '/wing', '/resident/r1', '/twin?body=points']) {
      const names = pageScenario(1, { loopMs, route }).map((p) => p.name);
      expect(names).toEqual(['warmup', 'play-a', 'body', 'play-b']);
    }
  });
  it('leaves pages without people alone', () => {
    for (const route of ['/system', '/hardware', '/physics', undefined]) {
      expect(pageScenario(1, { loopMs, route }).some((p) => p.name === 'body')).toBe(false);
    }
    expect(hasBodyControl('/twinkle')).toBe(false);
  });
});

describe('quickScenario', () => {
  it('is warm-up plus one steady phase', () => {
    expect(quickScenario().map((p) => p.name)).toEqual(['warmup', 'play-a']);
  });
});

describe('tier settling', () => {
  it('waits for the adaptive step-down before any steady phase, on every scenario', () => {
    const loopMs = loopCoverMs(420);
    for (const phases of [twinScenario(1, { loopMs }), pageScenario(1, { loopMs })]) {
      const firstSteady = phases.findIndex((p) => p.steady);
      const settled = phases.slice(0, firstSteady).some((p) => p.steps.includes(SETTLE_TIER));
      expect(settled).toBe(true);
    }
    // At least two PerformanceMonitor decision windows (2.5 s each) without a change.
    expect(SETTLE_TIER.settleTier.quietMs).toBeGreaterThanOrEqual(5000);
    expect(SETTLE_TIER.settleTier.maxMs).toBeGreaterThan(SETTLE_TIER.settleTier.quietMs);
  });
});

describe('pageScenario', () => {
  const loopMs = loopMsForRoute('/ward', 420);
  const phases = pageScenario(1, { loopMs });

  it('plays one full loop, then checks leaks over a second full loop', () => {
    expect(phases.map((p) => p.name)).toEqual(['warmup', 'play-a', 'play-b']);
    expect(phases.filter((p) => p.leakCheck).map((p) => p.name)).toEqual(['play-b']);
    for (const p of phases.filter((x) => x.steady)) expect(scenarioMs([p])).toBe(loopMs);
    expect(() => pageScenario()).toThrow();
  });

  it('uses the loop of what each page plays', () => {
    // Day pages: 86 400 day-s at 600× is 144 s; night pages: a 420 s recording at 4× is 105 s.
    expect(DAY_S / DAY_SPEED).toBe(144);
    for (const r of DAY_ROUTES) expect(loopMsForRoute(r, 420)).toBe(loopCoverMs(86400, 600));
    expect(loopMsForRoute('/resident/resident-1', 420)).toBe(loopCoverMs(420));
    expect(loopMsForRoute('/physics?t=3', 420)).toBe(loopCoverMs(420));
    expect(loopMsForRoute('/system', 420)).toBe(60000);
  });

  it('presses Play before its steady phases (day pages start paused)', () => {
    const firstSteady = phases.findIndex((p) => p.steady);
    const before = phases.slice(0, firstSteady).flatMap((p) => p.steps);
    expect(before.some((s) => s.ensurePlaying)).toBe(true);
    expect(PLAY_LABELS).toContain('Play the day');
  });

  it('is picked for every route but the twin', async () => {
    const { meta } = await readSiteRecording();
    expect(scenarioForRoute('/twin')).toBe('full');
    // The twin pinned to its episode, as the day's chapter pins link it.
    expect(scenarioForRoute(`/twin/${meta.id}?t=3`)).toBe('full');
    for (const r of [
      '/',
      '/ward',
      '/resident/resident-1',
      '/family',
      '/physics',
      '/system',
      '/hardware?x=1',
    ]) {
      expect(scenarioForRoute(r)).toBe('page');
    }
  });
});
