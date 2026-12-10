import { describe, expect, it } from 'vitest';
import reportText from '../../../public/perception/report.json?raw';
import perceptionUrl from '../../../../fixtures/recordings/wing_night_apt-1_perception.json.gz?inline';
import { parsePerceptionRecording } from '@/data/perception/recording';
import { parsePerceptionScores } from '@/data/perception/scores';
import { jsonAsset } from '@/test/fixtures';
import {
  confusionView,
  firstMoment,
  formatCount,
  formatMegabytes,
  headline,
  latencyView,
  loopWindow,
  nightVariant,
  rampIndex,
  RAMP_STEPS,
  urFallView,
  validationView,
  variantViews,
  weakestPosture,
} from './perceptionView';

const scores = parsePerceptionScores(JSON.parse(reportText));
const night = parsePerceptionRecording(await jsonAsset(perceptionUrl));
const views = variantViews(scores);
/** The night's latency, frame for frame, as its timing file gives it (data/perception/timing). */
const ms = night.frames.map((_, i) => 30 + ((i * 37) % 250));

describe('variant views', () => {
  it('joins scores, falls, events and model file per variant in the scorer order', () => {
    expect(views.map((v) => v.variant)).toEqual(scores.eval.variants.map((v) => v.variant));
    for (const v of views) {
      expect(v.falls.variant).toBe(v.variant);
      expect(v.events.variant).toBe(v.variant);
      expect(v.label).toBe(v.model.int8 ? 'INT8' : 'FP32');
    }
  });

  it('the headline is the variant the night ran, with that variant’s falls', () => {
    const h = headline(scores, views, night, ms);
    expect(h.variant.model.int8).toBe(night.spec.int8);
    expect(nightVariant(views, night)).toBe(h.variant);
    expect(h.episodes).toBe(scores.eval.falls.episodes);
    expect(h.activityHours).toBe(scores.eval.falls.activityHours);
  });

  it('the latency headline is the product path over the night, against its frame period', () => {
    const h = headline(scores, views, night, ms);
    expect(h.latency.frames).toBe(night.frames.length);
    expect(h.latency.max).toBe(Math.max(...ms));
    expect(h.latency.p50).toBeLessThanOrEqual(h.latency.p95);
    expect(h.latency.p95).toBeLessThanOrEqual(h.latency.max);
    expect(h.periodMs).toBeCloseTo(1000 / night.spec.rateHz);
    expect(h.overPeriod).toBeCloseTo(ms.filter((x) => x > h.periodMs).length / ms.length);
  });

  it('a missing piece is an error, not a placeholder', () => {
    expect(() => variantViews({ ...scores, events: [] })).toThrow(/care events/);
  });
});

describe('confusion', () => {
  const v = views[views.length - 1];
  const c = confusionView(scores.eval.postureClasses, v?.scores ?? views[0]!.scores);

  it('rows are the true postures, columns predicted then missed; shares sum to one per row', () => {
    expect(c.rows).toEqual(scores.eval.postureClasses);
    expect(c.columns[c.columns.length - 1]).toBe('missed');
    for (const row of c.cells) {
      const total = row.reduce((a, x) => a + x.share, 0);
      expect(total).toBeCloseTo(1, 9);
    }
  });

  it('names the weakest posture and its most common confusion', () => {
    const w = weakestPosture(c);
    const i = c.rows.indexOf(w.posture);
    expect(i).toBeGreaterThanOrEqual(0);
    for (let r = 0; r < c.rows.length; r += 1) {
      expect(c.cells[r]?.[r]?.share ?? 0).toBeGreaterThanOrEqual(w.share);
    }
    expect(w.confusedWith).not.toBe(w.posture);
  });

  it('ramp steps span the shares', () => {
    expect(rampIndex(0)).toBe(0);
    expect(rampIndex(1)).toBe(RAMP_STEPS - 1);
    expect(rampIndex(2)).toBe(RAMP_STEPS - 1);
  });
});

describe('night', () => {
  it('latency histogram covers every frame, percentiles in range', () => {
    const l = latencyView(ms, 10);
    expect(l.bins.reduce((a, b) => a + b.count, 0)).toBe(night.frames.length);
    expect(l.p50).toBeLessThanOrEqual(l.p95);
    expect(l.p95).toBeLessThanOrEqual(l.max);
  });

  it('loops on the first fall of the night, from just before someone is in view', () => {
    const m = firstMoment(night.frames);
    expect(m?.kind).toBe('fall');
    const at = night.frames.find((f) => f.t === m?.t);
    expect(['LyingOnFloor', 'SittingOnFloor']).toContain(at?.residentState);
    if (!m) return;
    const w = loopWindow(night.frames, m);
    expect(w.start).toBeLessThan(m.t);
    expect(w.end).toBeGreaterThan(m.t);
    const firstSeen = night.frames.find((f) => f.t >= w.start && f.people.length > 0);
    expect(firstSeen && firstSeen.t - w.start).toBeLessThanOrEqual(1 + 1e-6);
  });
});

describe('real data and validation', () => {
  it('reads the UR Fall metrics by name for every variant', () => {
    for (const v of views) {
      const u = urFallView(scores.eval.realDataset, v.variant);
      expect(u.sequences).toBeGreaterThan(0);
      expect(u.detected).toBeLessThanOrEqual(u.sequences);
      expect(u.recall).toBeGreaterThan(0);
      // The trivial baseline the page shows beside the model (audit E-04).
      expect(u.alwaysFloor.f1).toBeGreaterThan(0);
      expect(u.alwaysFloor.precision).toBeLessThanOrEqual(1);
      // The figure's window is the protocol's own (claims audit REAL-01: not typed in the page).
      expect(u.floorWindowS).toBeGreaterThan(0);
      expect(u.result.protocol).toContain(`floor state starts within ${u.floorWindowS} s`);
    }
  });

  it('the last round leaves the frozen configuration unimproved', () => {
    const v = validationView(scores);
    expect(v.last.round).toBe(scores.validation.rounds.length);
    expect(v.lastSummary.improved).toBe(false);
  });
});

describe('formatting', () => {
  it('counts and sizes', () => {
    expect(formatCount(616611840)).toBe('0.62 G');
    expect(formatCount(805036)).toBe('805 k');
    expect(formatMegabytes(865757)).toBe('0.87 MB');
    expect(formatMegabytes(32_251_300)).toBe('32 MB');
  });
});
