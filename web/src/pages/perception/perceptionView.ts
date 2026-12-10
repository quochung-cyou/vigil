/**
 * What the Perception page shows, derived from the synced scores
 * (perception/report.json) and the night's perception file. Every number is
 * read from those files; a missing piece is an error, never a placeholder.
 */
import type {
  PerceivedPosture,
  PerceptionFrame,
  PerceptionRecording,
  PersonState,
  RealDatasetResult,
  VariantScores,
} from '@/data/contract';
import {
  histogram,
  metric,
  percentile,
  realResultFor,
  summarizeRound,
  type HistogramBin,
  type RoundSummary,
} from '@/data/perception/derive';
import type {
  EventScores,
  FrameSource,
  ModelFile,
  PerceptionScores,
  ValidationRound,
  VariantFalls,
} from '@/data/perception/scores';

/** Where a re-score's cached frames come from, as the Rust note says it (scores_note::frames_from). */
export function framesFrom(f: FrameSource): string {
  return `frames rendered at commit ${f.renderedAt}; re-rendered at ${f.checkedAt} for ${f.checkedEpisodes.length} episodes, one per kind: byte-identical`;
}

export interface VariantView {
  variant: string;
  /** "INT8" / "FP32". */
  label: string;
  scores: VariantScores;
  falls: VariantFalls;
  events: EventScores;
  model: ModelFile;
}

function find<T extends { variant: string }>(
  items: readonly T[],
  variant: string,
  what: string,
): T {
  const found = items.find((x) => x.variant === variant);
  if (!found) throw new Error(`perception report: no ${what} for ${variant}`);
  return found;
}

/** Each scored variant with its falls, care events and model file, in the scorer's order. */
export function variantViews(s: PerceptionScores): VariantView[] {
  return s.eval.variants.map((v) => {
    const model = find(s.models, v.variant, 'model file');
    return {
      variant: v.variant,
      label: model.int8 ? 'INT8' : 'FP32',
      scores: v,
      falls: find(s.falls, v.variant, 'falls'),
      events: find(s.events, v.variant, 'care events'),
      model,
    };
  });
}

/** The variant the night ran (its spec says whether it is the INT8 model). */
export function nightVariant(
  views: readonly VariantView[],
  night: PerceptionRecording,
): VariantView {
  const v = views.find((x) => x.model.int8 === night.spec.int8);
  if (!v) throw new Error(`perception report: no ${night.spec.int8 ? 'INT8' : 'FP32'} variant`);
  return v;
}

export interface Headline {
  variant: VariantView;
  episodes: number;
  /** Hours of simulated activity in the scored episodes (false alarms per hour). */
  activityHours: number;
  /** Latency of the product path during the night (every frame the room node analysed). */
  latency: { p50: number; p95: number; max: number; frames: number };
  /** The room node's frame period, ms (1000 / its perception rate). */
  periodMs: number;
  /** Share of the night's frames that took longer than the frame period. */
  overPeriod: number;
}

/** `ms`: the night's latency, frame for frame (data/perception/timing frameLatencies). */
export function headline(
  s: PerceptionScores,
  views: readonly VariantView[],
  night: PerceptionRecording,
  ms: readonly number[],
): Headline {
  const periodMs = 1000 / night.spec.rateHz;
  return {
    variant: nightVariant(views, night),
    episodes: s.eval.falls.episodes,
    activityHours: s.eval.falls.activityHours,
    latency: {
      p50: percentile(ms, 0.5),
      p95: percentile(ms, 0.95),
      max: Math.max(...ms),
      frames: ms.length,
    },
    periodMs,
    overPeriod: ms.filter((x) => x > periodMs).length / Math.max(1, ms.length),
  };
}

export interface LatencyView {
  bins: HistogramBin[];
  p50: number;
  p95: number;
  max: number;
  frames: number;
}

/** Per-frame inference + decoding time over the night (its timing file's), in `binMs` bins. */
export function latencyView(values: readonly number[], binMs: number): LatencyView {
  return {
    bins: histogram(values, binMs),
    p50: percentile(values, 0.5),
    p95: percentile(values, 0.95),
    max: Math.max(...values),
    frames: values.length,
  };
}

export interface ConfusionCell {
  truth: string;
  predicted: string;
  count: number;
  /** Share of the true posture's frames. */
  share: number;
}

export interface ConfusionView {
  rows: string[];
  columns: string[];
  cells: ConfusionCell[][];
  /** Frames of each true posture. */
  totals: number[];
}

/**
 * Steps of the validated sequential blue ramp (charts.module.css --seq-0 …
 * --seq-12: dataviz palette steps 700 → 100, so dark mode runs dark = none to
 * light = all).
 */
export const RAMP_STEPS = 13;
/** Ramp steps from here on are light enough for near-black text. */
export const LIGHT_FROM = 7;

/** The ramp step for a share in [0, 1]. */
export function rampIndex(share: number): number {
  return Math.min(RAMP_STEPS - 1, Math.max(0, Math.round(share * (RAMP_STEPS - 1))));
}

/** Rows: true posture; columns: predicted posture, then "missed" (no person found). */
export function confusionView(postures: readonly string[], v: VariantScores): ConfusionView {
  const columns = [...postures, 'missed'];
  const totals = v.postureConfusion.map((row) => row.reduce((a, b) => a + b, 0));
  return {
    rows: [...postures],
    columns,
    totals,
    cells: v.postureConfusion.map((row, i) =>
      row.map((count, j) => ({
        truth: postures[i] as string,
        predicted: columns[j] as string,
        count,
        share: (totals[i] as number) > 0 ? count / (totals[i] as number) : 0,
      })),
    ),
  };
}

/** The true posture with the lowest share predicted right, and what it was most often taken for. */
export function weakestPosture(view: ConfusionView): {
  posture: string;
  share: number;
  confusedWith: string;
} {
  let best = { posture: '', share: Infinity, confusedWith: '' };
  view.cells.forEach((row, i) => {
    const right = row[i]?.share ?? 0;
    if ((view.totals[i] ?? 0) === 0 || right >= best.share) return;
    let other = -1;
    row.forEach((c, j) => {
      if (j !== i && (other < 0 || c.count > (row[other]?.count ?? 0))) other = j;
    });
    best = {
      posture: view.rows[i] as string,
      share: right,
      confusedWith: view.columns[other] as string,
    };
  });
  return best;
}

export interface UrFallView {
  result: RealDatasetResult;
  sequences: number;
  detected: number;
  falseAlarms: number;
  frames: number;
  precision: number;
  recall: number;
  f1: number;
  accuracy: number;
  /** The trivial baseline on the same frames: always answering "on the floor". */
  alwaysFloor: { precision: number; recall: number; f1: number };
  /** The window a floor reading must start in to count, s, as the protocol states it. */
  floorWindowS: number;
}

/** "detected if the floor state starts within 30 s of the first 'lying' frame". */
const FLOOR_WINDOW = /floor state starts within (\d+(?:\.\d+)?) s\b/;

/** The UR Fall result for a variant, by the scorer's metric names. */
export function urFallView(results: readonly RealDatasetResult[], variant: string): UrFallView {
  const result = realResultFor(results, variant);
  if (!result) throw new Error(`perception report: no real-data result for ${variant}`);
  const m = (name: string) => metric(result.metrics, name);
  const windowText = FLOOR_WINDOW.exec(result.protocol)?.[1];
  if (windowText === undefined) {
    throw new Error(`perception report: the ${variant} protocol states no floor-state window`);
  }
  return {
    result,
    floorWindowS: Number(windowText),
    sequences: m('sequences'),
    detected: m('sequences with the fall detected'),
    falseAlarms: m('false alarms before the fall'),
    frames: m('frames scored'),
    precision: m('frame precision (on the floor)'),
    recall: m('frame recall (on the floor)'),
    f1: m('frame F1'),
    accuracy: m('frame accuracy'),
    alwaysFloor: {
      precision: m("baseline 'always on the floor': precision"),
      recall: m("baseline 'always on the floor': recall"),
      f1: m("baseline 'always on the floor': F1"),
    },
  };
}

export interface ValidationView {
  rounds: RoundSummary[];
  last: ValidationRound;
  lastSummary: RoundSummary;
}

export function validationView(s: PerceptionScores): ValidationView {
  const rounds = s.validation.rounds.map(summarizeRound);
  const last = s.validation.rounds[s.validation.rounds.length - 1];
  const lastSummary = rounds[rounds.length - 1];
  if (!last || !lastSummary) throw new Error('perception report: no validation rounds');
  return { rounds, last, lastSummary };
}

/** Short posture names for chart axes (the classes the model votes on). */
export const POSTURE_SHORT: Record<PerceivedPosture, string> = {
  LyingInBed: 'Lying in bed',
  SittingInBed: 'Sitting in bed',
  SittingOnBedEdge: 'On bed edge',
  Standing: 'Standing',
  Walking: 'Walking',
  SittingInChair: 'In chair',
  LyingOnFloor: 'Lying on floor',
  SittingOnFloor: 'Sitting on floor',
};

export function postureShort(name: string): string {
  if (name === 'missed') return 'Missed';
  return name in POSTURE_SHORT ? POSTURE_SHORT[name as PerceivedPosture] : name;
}

/** The night moment the page loops on: the first fall, else the first bed exit. */
export interface Moment {
  kind: 'fall' | 'bed exit';
  t: number;
}

const FLOOR: readonly PersonState[] = ['LyingOnFloor', 'SittingOnFloor'];

export function firstMoment(frames: readonly PerceptionFrame[]): Moment | null {
  const fall = frames.find((f) => FLOOR.includes(f.residentState));
  if (fall) return { kind: 'fall', t: fall.t };
  const exit = frames.find((f) => f.residentState === 'SittingOnBedEdge');
  return exit ? { kind: 'bed exit', t: exit.t } : null;
}

/** Seconds the loop may start before the moment, and runs after it. */
export const LOOP_LEAD_S = 8;
export const LOOP_TAIL_S = 14;

/**
 * The stretch of the night the page loops: from just before the camera
 * first finds someone in the lead-up (no empty room), to a while after.
 */
export function loopWindow(
  frames: readonly PerceptionFrame[],
  moment: Moment,
): { start: number; end: number } {
  const from = moment.t - LOOP_LEAD_S;
  const seen = frames.find((f) => f.t >= from && f.t <= moment.t && f.people.length > 0);
  return { start: Math.max(from, (seen?.t ?? from) - 1), end: moment.t + LOOP_TAIL_S };
}

/** Megabytes: two decimals under 10, none above. */
export function formatMegabytes(bytes: number): string {
  const mb = bytes / 1e6;
  return `${mb < 10 ? mb.toFixed(2) : mb.toFixed(0)} MB`;
}

/** 616611840 → "0.62 G"; 805036 → "805 k". */
export function formatCount(n: number): string {
  if (n >= 1e8) return `${(n / 1e9).toFixed(2)} G`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)} M`;
  if (n >= 1e3) return `${Math.round(n / 1e3)} k`;
  return String(n);
}
