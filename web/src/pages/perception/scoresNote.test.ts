/**
 * The Perception page shows no scores note and none of the cards it no longer
 * carries (the real-video result, the re-score, the validation rounds, the
 * bathroom notes): no source places them, and no view the page shows renders
 * a scores-note fact. The scores it shows are on simulated frames and it says
 * so; the latency tile names what it times and where.
 */
import { createElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import reportText from '../../../public/perception/report.json?raw';
import { parsePerceptionScores } from '@/data/perception/scores';
import { Headline } from './Headline';
import { ModelCard } from './ModelCard';
import { PostureConfusion } from './PostureConfusion';
import { IouByClass, LatencyCharts, VariantScoresChart } from './ScoreCharts';
import { confusionView, variantViews, type Headline as HeadlineData } from './perceptionView';

/** The site's source files (web/src, by path from it), tests and generated code left out. */
const SOURCES = Object.fromEntries(
  Object.entries(
    import.meta.glob<string>('/src/**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true }),
  )
    .map(([path, text]) => [path.replace(/^\/src\//, ''), text] as const)
    .filter(([path]) => !/\.test\.tsx?$/.test(path) && !path.includes('/generated/')),
);

const scores = parsePerceptionScores(JSON.parse(reportText));
const views = variantViews(scores);
const shipped = views.length - 1;
const deployed = views[shipped]!;
/** The headline as the page builds it, with the test split's latency standing in for the night's. */
const head: HeadlineData = {
  variant: deployed,
  episodes: scores.eval.falls.episodes,
  activityHours: scores.eval.falls.activityHours,
  latency: {
    p50: deployed.scores.latencyMsP50,
    p95: deployed.scores.latencyMsP95,
    max: deployed.scores.latencyMsP95,
    frames: 1,
  },
  periodMs: 1000 / scores.eval.spec.rateHz,
  overPeriod: 0,
};

describe('the Perception page', () => {
  it('places no scores note and none of the cards it no longer shows', () => {
    const placing = Object.keys(SOURCES).filter((path) =>
      /<ScoresNote\b|\buseScoresNote\b|<RealData\b|<Rescore\b|<Validation\b|<OpenGaps\b/.test(SOURCES[path] ?? ''),
    );
    expect(placing).toEqual([]);
    const page = SOURCES['pages/perception/PerceptionPage.tsx'] ?? '';
    expect(page).toMatch(/<Headline\b/);
    // The scores the page shows are on simulated frames, and it says so.
    expect(page).toContain('Scored on simulated frames it never trained on');
  });

  it('the latency tile names what it times and where', () => {
    const tile = renderToStaticMarkup(createElement(Headline, { data: head, cpu: scores.eval.cpu }));
    expect(tile).toContain('Latency per frame');
    expect(tile).toContain(`inference + decoding, ${deployed.label}, 1 thread on ${scores.eval.cpu}`);
    expect(tile).not.toMatch(/not measured|host CPU/);
  });

  it('no view the page shows renders a scores-note fact', () => {
    const night = { bins: [{ x0: 80, x1: 90, count: 1 }], p50: 85, p95: 85, max: 85, frames: 1 };
    const confusion = confusionView(scores.eval.postureClasses, deployed.scores);
    const shown: [string, ReactElement][] = [
      ['Headline', createElement(Headline, { data: head, cpu: scores.eval.cpu })],
      ['IouByClass', createElement(IouByClass, { views, shipped })],
      ['VariantScoresChart', createElement(VariantScoresChart, { views, shipped })],
      ['PostureConfusion', createElement(PostureConfusion, { view: confusion, variant: deployed.label })],
      ['ModelCard', createElement(ModelCard, { spec: scores.eval.spec, scores, views, cameraHeight: 180 })],
      ['LatencyCharts', createElement(LatencyCharts, { views, shipped, night, cpu: scores.eval.cpu, binMs: 10 })],
    ];
    for (const [name, el] of shown) {
      expect(renderToStaticMarkup(el), name).not.toMatch(/data-scores-(note|fact|full|details)/);
    }
  });
});
