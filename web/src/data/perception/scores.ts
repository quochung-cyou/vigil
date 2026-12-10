/**
 * The perception scores the website shows (`perception/report.json`),
 * assembled by tools/perception/sync_web.py from the scorer's output
 * (vigil_perception_eval): the frame-level report (contract
 * PerceptionReport), the care-event table, the validation rounds that chose
 * the post-processing rules, the shipped model files and the UR Fall trace
 * summary. Every number on the Perception page comes from here.
 */
import type {
  FallScores,
  PerceptionReport,
  RealDatasetResult,
  VariantScores,
} from '@/data/contract';
import type { JsonObject } from '@/data/feeds/jsonChecks';
import { checks, parseSpec, type Checks } from './checks';

export const SCORES_GENERATOR = 'tools/perception/sync_web.py';

/** Event-level falls of one variant on the held-out test episodes. */
export interface VariantFalls {
  variant: string;
  falls: number;
  detected: number;
  recall: number;
  falseAlarms: number;
  precision: number;
  medianTimeToDetectS: number;
  /** False alarms scaled to a 10-hour night of the same activity mix. */
  falseAlarmsPerNight: number;
}

export interface EventScores {
  variant: string;
  /** Share of the test-episode frames whose resident state equals the truth. */
  stateAgreement: number;
  stateFrames: number;
  bedExitsDetected: number;
  trueBedExits: number;
  falseBedExits: number;
  falseWithoutAid: number;
}

export interface ValidationConfiguration {
  configuration: string;
  stateAgreement: number;
  falls: number;
  fallsDetected: number;
  falseFalls: number;
  trueBedExits: number;
  bedExitsDetected: number;
  falseBedExits: number;
  falseWithoutAid: number;
  medianTimeToDetectS: number;
  /** The declared objective (validation.weights), checked against the stated cost where one is stated. */
  cost: number;
  costStated: boolean;
  falseEvents: number;
  /** The night-motivated rule this configuration changes, if any. */
  nightRule: string | null;
}

export interface ValidationRound {
  round: number;
  source: string;
  doc: string;
  configurations: ValidationConfiguration[];
}

export interface CostWeights {
  missedFall: number;
  missedBedExit: number;
  falseEvent: number;
}

export interface ModelFile {
  variant: string;
  name: string;
  int8: boolean;
  file: string;
  bytes: number;
  sha256: string;
}

export interface UrFallTrace {
  source: string;
  variant: string;
  steps: number;
  sequences: number;
  peoplePerStepMedian: number;
  peoplePerStepMax: number;
  peoplePerStep: { people: number; steps: number }[];
  detections: number;
  detectionsByRole: { role: string; count: number }[];
  detectionsByPosture: { posture: string; count: number }[];
  residentStates: { state: string; steps: number }[];
}

/** One configuration's event scores in the re-score (the scorer's keys). */
export interface RescoreTally {
  falls: number;
  fallsDetected: number;
  medianTimeToDetectS: number;
  falseFalls: number;
  trueBedExits: number;
  bedExitsDetected: number;
  falseBedExits: number;
  falseWithoutAid: number;
  falseEvents: number;
  stateAgreement: number;
  stateFrames: number;
}

/** One variant re-scored at HEAD: the published row, the floor-exit rules off and on. */
export interface RescoreVariant {
  variant: string;
  /** Whether the "off" run equals the published numbers (null: none to compare). */
  reproduced: boolean | null;
  published: Partial<RescoreTally> | null;
  off: RescoreTally;
  on: RescoreTally;
  framesScored: number;
  framesDiffer: number;
  onRightOffWrong: number;
  offRightOnWrong: number;
  bothWrong: number;
}

/** A configuration's cost under the declared objective and its state agreement. */
export interface CostedConfiguration {
  configuration: string;
  cost: number;
  stateAgreement: number;
}

/**
 * Where an on/off run's cached frames come from: rendered once at one
 * commit, and the first episode of each kind rendered again by the scoring
 * run, byte-identical (a run scores no other cache).
 */
export interface FrameSource {
  renderedAt: string;
  sha256: string;
  checkedAt: string;
  checkedEpisodes: string[];
  checkedFrames: number;
}

/** The validation round at the re-score's commit, as the protocol reads it, and validation off/on. */
export interface ValidationHead {
  doc: string;
  onOffDoc: string;
  commit: string;
  frameSource: FrameSource;
  candidate: CostedConfiguration;
  floorExitOff: CostedConfiguration;
  /** The protocol keeps the floor-exit rules: cheaper, or as cheap with the higher state agreement. */
  keepsFloorExit: boolean;
  bestChange: CostedConfiguration;
  /** No single change is cheaper (or as cheap with the higher state agreement) than `p0()`: the validation episodes' choice with the floor-exit rules. */
  fixedPoint: boolean;
  deployed: {
    variant: string;
    off: RescoreTally;
    on: RescoreTally;
    framesScored: number;
    framesDiffer: number;
    onRightOffWrong: number;
    offRightOnWrong: number;
    bothWrong: number;
    /** Frames the rules hold a floor state while the resident is truly up (and the rules-off reading is right). */
    floorHeld: { frames: number; runs: number; longestS: number; byKind: Record<string, number> };
    /** Frames the rules read the other floor state than the true one (and the rules-off reading is right). */
    floorMisread: { frames: number };
    agreeLostByKind: Record<string, number>;
  };
}

/** The test episodes re-rendered by today's simulator and scored with the rules off and on. */
/**
 * A re-score kept as a dated record of another model than the shipped one
 * (tools/perception/sync_web.py's DATED marker): that model's name and its
 * files' sha256 by variant (int8 always).
 */
export interface DatedRecord {
  model: string;
  modelSha256: Record<string, string>;
}

export interface Rescore {
  source: string;
  doc: string;
  /** The commit the episodes were scored at. */
  commit: string;
  episodes: number;
  frames: number;
  frameSource: FrameSource;
  variants: RescoreVariant[];
  validation: ValidationHead;
  /** Present when the re-score is a dated record, not the shipped model's. */
  dated?: DatedRecord;
}

export interface SourceFile {
  path: string;
  sha256: string;
  bytes: number;
}

export interface PerceptionScores {
  generator: string;
  sources: SourceFile[];
  eval: PerceptionReport;
  /** Per variant (eval.falls is the last scored variant's only). */
  falls: VariantFalls[];
  events: EventScores[];
  validation: {
    weights: CostWeights;
    /** Every rule first designed while looking at the night (the disclosure). */
    nightRules: string[];
    /** Those the frozen configuration keeps on. */
    nightRulesOn: string[];
    rounds: ValidationRound[];
  };
  models: ModelFile[];
  urFallTrace: UrFallTrace;
  rescore: Rescore;
}

const c: Checks = checks('perception/report.json');

/** The object at `path`, after checking that each of `keys` is a number. */
function numbersOf(o: unknown, keys: readonly string[], path: string): JsonObject {
  const obj = c.object(o, path);
  for (const k of keys) c.num(obj, k, `${path}.`);
  return obj;
}

const VARIANT_KEYS = [
  'meanIou',
  'pck005',
  'pck010',
  'postureAccuracy',
  'latencyMsP50',
  'latencyMsP95',
] as const;
const FALL_KEYS = [
  'episodes',
  'falls',
  'detected',
  'falseAlarms',
  'precision',
  'recall',
  'medianTimeToDetectS',
  'activityHours',
  'falseAlarmsPerNight',
] as const;
const VARIANT_FALL_KEYS = [
  'falls',
  'detected',
  'recall',
  'falseAlarms',
  'precision',
  'medianTimeToDetectS',
  'falseAlarmsPerNight',
] as const;
const EVENT_KEYS = [
  'stateAgreement',
  'stateFrames',
  'bedExitsDetected',
  'trueBedExits',
  'falseBedExits',
  'falseWithoutAid',
] as const;
const RESCORE_KEYS = [
  'falls',
  'fallsDetected',
  'medianTimeToDetectS',
  'falseFalls',
  'trueBedExits',
  'bedExitsDetected',
  'falseBedExits',
  'falseWithoutAid',
  'falseEvents',
  'stateAgreement',
  'stateFrames',
] as const;
const RESCORE_FRAME_KEYS = [
  'framesScored',
  'framesDiffer',
  'onRightOffWrong',
  'offRightOnWrong',
  'bothWrong',
] as const;

function frameSourceOf(data: unknown, commit: string, path: string): void {
  const f = numbersOf(data, ['checkedFrames'], path);
  for (const k of ['renderedAt', 'sha256', 'checkedAt']) c.str(f, k, `${path}.`);
  if (f.checkedAt !== commit) c.fail(`${path}: checked at ${String(f.checkedAt)}, scored at ${commit}`);
  if (c.list(f, 'checkedEpisodes', `${path}.`).length === 0) c.fail(`${path}: no episode checked`);
}

function parseRescore(data: unknown): Rescore {
  const o = numbersOf(data, ['episodes', 'frames'], 'rescore');
  c.str(o, 'source', 'rescore.');
  c.str(o, 'doc', 'rescore.');
  c.str(o, 'commit', 'rescore.');
  const variants = c.list(o, 'variants', 'rescore.');
  if (variants.length === 0) c.fail('rescore.variants is empty');
  variants.forEach((v, i) => {
    const path = `rescore.variants[${i}]`;
    const row = numbersOf(v, RESCORE_FRAME_KEYS, path);
    c.str(row, 'variant', `${path}.`);
    numbersOf(row.off, RESCORE_KEYS, `${path}.off`);
    numbersOf(row.on, RESCORE_KEYS, `${path}.on`);
    const differ = row.framesDiffer as number;
    const sum = (row.onRightOffWrong as number) + (row.offRightOnWrong as number) + (row.bothWrong as number);
    if (differ !== sum) c.fail(`${path}: framesDiffer ${differ} is not the sum of its parts (${sum})`);
  });
  frameSourceOf(o.frameSource, o.commit as string, 'rescore.frameSource');
  const vh = c.object(o.validation, 'rescore.validation');
  c.str(vh, 'commit', 'rescore.validation.');
  frameSourceOf(vh.frameSource, vh.commit as string, 'rescore.validation.frameSource');
  for (const k of ['candidate', 'floorExitOff', 'bestChange']) {
    const row = numbersOf(vh[k], ['cost', 'stateAgreement'], `rescore.validation.${k}`);
    c.str(row, 'configuration', `rescore.validation.${k}.`);
  }
  if (typeof vh.keepsFloorExit !== 'boolean' || typeof vh.fixedPoint !== 'boolean')
    c.fail('rescore.validation: keepsFloorExit and fixedPoint must be booleans');
  const d = numbersOf(vh.deployed, RESCORE_FRAME_KEYS, 'rescore.validation.deployed');
  numbersOf(d.off, RESCORE_KEYS, 'rescore.validation.deployed.off');
  numbersOf(d.on, RESCORE_KEYS, 'rescore.validation.deployed.on');
  numbersOf(d.floorHeld, ['frames', 'runs', 'longestS'], 'rescore.validation.deployed.floorHeld');
  numbersOf(d.floorMisread, ['frames'], 'rescore.validation.deployed.floorMisread');
  if (o.dated !== undefined) parseDated(o.dated);
  return o as unknown as Rescore;
}

const SHA256 = /^[0-9a-f]{64}$/;

/** The dated marker: a named model, and a sha256 for int8 and for every other variant it gives. */
function parseDated(data: unknown): void {
  const d = c.object(data, 'rescore.dated');
  if (c.str(d, 'model', 'rescore.dated.') === '') c.fail('rescore.dated.model is empty');
  const shas = c.object(d.modelSha256, 'rescore.dated.modelSha256');
  if (!('int8' in shas)) c.fail('rescore.dated.modelSha256 has no int8');
  for (const [variant, sha] of Object.entries(shas))
    if (typeof sha !== 'string' || !SHA256.test(sha))
      c.fail(`rescore.dated.modelSha256.${variant} is not a sha256`);
}

const CONFIG_KEYS = [
  'stateAgreement',
  'falls',
  'fallsDetected',
  'falseFalls',
  'trueBedExits',
  'bedExitsDetected',
  'falseBedExits',
  'falseWithoutAid',
  'medianTimeToDetectS',
  'cost',
  'falseEvents',
] as const;

function classScores(o: JsonObject, key: string, path: string): void {
  c.list(o, key, `${path}.`).forEach((s, i) => {
    const score = c.object(s, `${path}.${key}[${i}]`);
    c.str(score, 'class', `${path}.${key}[${i}].`);
    c.num(score, 'value', `${path}.${key}[${i}].`);
  });
}

function parseEval(data: unknown): PerceptionReport {
  const o = c.object(data, 'eval');
  const spec = parseSpec(c, o.spec, 'eval.spec');
  const postureClasses = c.strings(o, 'postureClasses', 'eval.');
  const variants = c.list(o, 'variants', 'eval.');
  if (variants.length === 0) c.fail('eval.variants is empty');
  variants.forEach((v, i) => {
    const path = `eval.variants[${i}]`;
    const variant = numbersOf(v, VARIANT_KEYS, path);
    c.str(variant, 'variant', `${path}.`);
    classScores(variant, 'segmentationIou', path);
    const rows = c.list(variant, 'postureConfusion', `${path}.`);
    if (rows.length !== postureClasses.length)
      c.fail(`${path}.postureConfusion should have ${postureClasses.length} rows`);
    rows.forEach((r, j) =>
      c.numbers(r, postureClasses.length + 1, `${path}.postureConfusion[${j}]`),
    );
  });
  numbersOf(o.falls, FALL_KEYS, 'eval.falls');
  c.list(o, 'realDataset', 'eval.').forEach((r, i) => {
    const path = `eval.realDataset[${i}]`;
    const result = c.object(r, path);
    for (const k of ['name', 'url', 'protocol', 'notes']) c.str(result, k, `${path}.`);
    classScores(result, 'metrics', path);
  });
  const frames = c.numbers(o.datasetFrames, 3, 'eval.datasetFrames');
  return {
    spec,
    postureClasses,
    datasetFrames: [frames[0] as number, frames[1] as number, frames[2] as number],
    testSplit: c.str(o, 'testSplit', 'eval.'),
    variants: variants as VariantScores[],
    falls: o.falls as FallScores,
    cpu: c.str(o, 'cpu', 'eval.'),
    realDataset: o.realDataset as RealDatasetResult[],
  };
}

export function parsePerceptionScores(data: unknown): PerceptionScores {
  const o = c.object(data, 'the file');
  const generator = c.str(o, 'generator', '');
  if (generator !== SCORES_GENERATOR)
    c.fail(`written by ${generator}, expected ${SCORES_GENERATOR}`);
  const sources = c.list(o, 'sources', '');
  sources.forEach((s, i) => {
    const src = c.object(s, `sources[${i}]`);
    c.str(src, 'path', `sources[${i}].`);
    c.str(src, 'sha256', `sources[${i}].`);
  });
  const report = parseEval(o.eval);
  const falls = c.list(o, 'falls', '');
  falls.forEach((f, i) =>
    c.str(numbersOf(f, VARIANT_FALL_KEYS, `falls[${i}]`), 'variant', `falls[${i}].`),
  );
  const events = c.list(o, 'events', '');
  events.forEach((e, i) =>
    c.str(numbersOf(e, EVENT_KEYS, `events[${i}]`), 'variant', `events[${i}].`),
  );
  const validation = c.object(o.validation, 'validation');
  const weights = numbersOf(
    validation.weights,
    ['missedFall', 'missedBedExit', 'falseEvent'],
    'validation.weights',
  );
  const nightRules = c.strings(validation, 'nightRules', 'validation.');
  const nightRulesOn = c.strings(validation, 'nightRulesOn', 'validation.');
  if (nightRulesOn.some((r) => !nightRules.includes(r)))
    c.fail('validation.nightRulesOn names a rule not in nightRules');
  const rounds = c.list(validation, 'rounds', 'validation.');
  if (rounds.length === 0) c.fail('validation.rounds is empty');
  rounds.forEach((r, i) => {
    const path = `validation.rounds[${i}]`;
    const round = c.object(r, path);
    c.num(round, 'round', `${path}.`);
    c.list(round, 'configurations', `${path}.`).forEach((cfg, j) => {
      const p = `${path}.configurations[${j}]`;
      c.str(numbersOf(cfg, CONFIG_KEYS, p), 'configuration', `${p}.`);
    });
  });
  const models = c.list(o, 'models', '');
  models.forEach((m, i) => {
    const model = c.object(m, `models[${i}]`);
    c.str(model, 'variant', `models[${i}].`);
    c.num(model, 'bytes', `models[${i}].`);
  });
  const trace = numbersOf(
    o.urFallTrace,
    ['steps', 'sequences', 'peoplePerStepMedian', 'peoplePerStepMax', 'detections'],
    'urFallTrace',
  );
  c.list(trace, 'peoplePerStep', 'urFallTrace.');
  c.list(trace, 'detectionsByRole', 'urFallTrace.');
  c.list(trace, 'residentStates', 'urFallTrace.');
  return {
    generator,
    sources: sources as SourceFile[],
    eval: report,
    falls: falls as VariantFalls[],
    events: events as EventScores[],
    validation: {
      weights: weights as unknown as CostWeights,
      nightRules,
      nightRulesOn,
      rounds: rounds as ValidationRound[],
    },
    models: models as ModelFile[],
    urFallTrace: trace as unknown as UrFallTrace,
    rescore: parseRescore(o.rescore),
  };
}
