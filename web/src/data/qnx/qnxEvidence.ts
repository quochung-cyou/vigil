/**
 * What the product produced on QNX, as published by tools/web_evidence/sync.py
 * into public/qnx/ (byte copies of docs/results/qnx plus files derived from
 * the QNX console and the per-call timings). Parsing only checks what the
 * pages rely on; anything missing is an error, never a default.
 */
import { invalid, isObject, requireArray, requireNumber, requireObject, type JsonObject } from '@/data/feeds/jsonChecks';

export interface TimingStats {
  n: number;
  p50Us: number;
  p90Us: number;
  p99Us: number;
  meanUs: number;
  maxUs: number;
}

export interface OsTiming {
  os: string;
  timing: Record<string, TimingStats>;
}

/** Open loop: the same recorded input through the product in-process on Linux and as QNX processes. */
export interface OpenLoopCheck {
  pass: boolean;
  sameInput: boolean;
  radarEstimates: number;
  radarIdentical: number;
  eventsIdentical: number;
  eventsUnmatched: number;
  modeChanges: number;
  modesEqual: boolean;
}

/** Closed loop: the whole world with the product in-process vs in node processes on another OS. */
export interface ClosedLoopReport {
  durationS: number;
  nodesOs: string;
  localWallS: number;
  remoteWallS: number;
  pass: boolean;
  framesCompared: number;
  perceptionFrames: number;
  perceivedStateMismatches: number;
  eventsA: number;
  eventsB: number;
  eventsEqual: number;
  eventMismatches: number;
  breathingA: number;
  breathingIdentical: number;
  breathingMaxAbsDiffBpm: number;
  robotMaxPositionDiffM: number;
}

export interface MessagePassingBench {
  node: string;
  payloadBytes: number;
  roundTrip: TimingStats;
}

export interface QnxSummary {
  openLoop: OpenLoopCheck;
  /** The closed loop on QNX; null until it has been measured. */
  closedLoop: ClosedLoopReport | null;
  qnx: OsTiming;
  linux: OsTiming;
  messagePassing: MessagePassingBench[];
  notes: string[];
}

export interface ProtocolVariant {
  name: string;
  doc: string;
}

/** One `hogs` sample of a process: CPU ms in the sample, % of one CPU, memory. */
export interface CpuSample {
  msec: number;
  sysPct: number;
  memoryK: number;
}

/** One `pidin mem` sample of a process (KiB). */
export interface MemorySample {
  state: string;
  codeK: number;
  dataK: number;
  stackK: number;
  stackMaxK: number;
  heapK: number;
}

export interface QnxProcess {
  binary: string;
  pid: number;
  priority: string;
  /** The name it attached under (name_attach), e.g. vigil-care; null for the gateway. */
  registeredName: string | null;
  /** The names.rs constant of that name (CEILING, CARE, ROBOT). */
  nameConst: string | null;
  /** TCP address it listened on (the gateway). */
  listen: string | null;
  purpose: string;
  cpu: CpuSample[];
  memory: MemorySample[];
}

export interface QnxProcesses {
  os: string;
  vcpus: number;
  hogs: { iterations: number; sampleS: number; samples: number };
  names: Record<string, string>;
  protocol: Record<string, ProtocolVariant[]>;
  processes: QnxProcess[];
}

/** Every timed call of one request type on one link, in the order it was sent. */
export interface TimedLink {
  /** "gateway->vigil-care". */
  link: string;
  nodeConst: string;
  /** "CareReq::Observe". */
  request: string;
  run: string;
  count: number;
  /**
   * Calls per second the run replayed: its schedule (recording rate or RadarConfig rate),
   * not a measurement, since the run kept no per-call timestamps (see rateSource).
   */
  ratePerS: number;
  rateSource: string;
  roundTripUs: Float32Array;
  handlerUs: Float32Array;
}

export interface QnxCalls {
  bus: string;
  os: string;
  /** Whether the run kept per-call timestamps; without them no rate is a measurement. */
  timestamps: boolean;
  links: TimedLink[];
}

/** One care event an open loop produced (resim.events of the run). */
export interface RunEvent {
  t: number;
  kind: string;
  severity: string;
  source: string;
  message: string;
}

/** The care events of one OS's open loop over the night recording. */
export interface EventLane {
  os: string;
  events: RunEvent[];
}

/**
 * events.json: the QNX and the Linux open loop's events, one lane each, over the recording both
 * replayed: `durationS` is its length (its meta.durationS, which sync.py checks against the run's
 * pinned input), the span the runs cover; every event lies within it.
 */
export interface RunEvents {
  durationS: number;
  qnx: EventLane;
  linux: EventLane;
}

export interface QnxEvidence {
  summary: QnxSummary;
  linuxIpc: ClosedLoopReport;
  processes: QnxProcesses;
  calls: QnxCalls;
  events: RunEvents;
}

function str(o: JsonObject, key: string, path: string): string {
  const v = o[key];
  if (typeof v !== 'string') throw invalid(`"${path}${key}" is missing or not text`);
  return v;
}

function strOrNull(o: JsonObject, key: string, path: string): string | null {
  const v = o[key];
  if (v === null) return null;
  if (typeof v !== 'string') throw invalid(`"${path}${key}" is not text or null`);
  return v;
}

function bool(o: JsonObject, key: string, path: string): boolean {
  const v = o[key];
  if (typeof v !== 'boolean') throw invalid(`"${path}${key}" is missing or not true/false`);
  return v;
}

function objects(o: JsonObject, key: string, path: string): JsonObject[] {
  return requireArray(o, key, path).map((item, i) => {
    if (!isObject(item)) throw invalid(`"${path}${key}[${i}]" is not an object`);
    return item;
  });
}

function numbers(o: JsonObject, key: string, path: string): Float32Array {
  const list = requireArray(o, key, path);
  const out = new Float32Array(list.length);
  list.forEach((v, i) => {
    if (typeof v !== 'number' || !Number.isFinite(v)) throw invalid(`"${path}${key}[${i}]" is not a number`);
    out[i] = v;
  });
  return out;
}

export function parseTiming(o: JsonObject, path: string): TimingStats {
  return {
    n: requireNumber(o, 'n', path),
    p50Us: requireNumber(o, 'p50_us', path),
    p90Us: requireNumber(o, 'p90_us', path),
    p99Us: requireNumber(o, 'p99_us', path),
    meanUs: requireNumber(o, 'mean_us', path),
    maxUs: requireNumber(o, 'max_us', path),
  };
}

function parseOsTiming(o: JsonObject, path: string): OsTiming {
  const timing = requireObject(o, 'timing', path);
  return {
    os: str(o, 'os', path),
    timing: Object.fromEntries(
      Object.keys(timing).map((k) => [k, parseTiming(requireObject(timing, k, `${path}timing.`), `${path}timing.${k}.`)]),
    ),
  };
}

/** A closed-loop report (closed_loop_*report.json, or summary.closedLoop). */
export function parseClosedLoop(data: unknown, path = ''): ClosedLoopReport {
  if (!isObject(data)) throw invalid(`${path || 'the closed-loop report'} is not an object`);
  const m = requireObject(data, 'match', path);
  const p = `${path}match.`;
  return {
    durationS: requireNumber(data, 'durationS', path),
    nodesOs: str(data, 'nodesOs', path),
    localWallS: requireNumber(data, 'localWallS', path),
    remoteWallS: requireNumber(data, 'qnxWallS', path),
    pass: bool(m, 'pass', p),
    framesCompared: requireNumber(m, 'frames_compared', p),
    perceptionFrames: requireNumber(m, 'perception_frames', p),
    perceivedStateMismatches: requireNumber(m, 'perceived_state_mismatches', p),
    eventsA: requireNumber(m, 'events_a', p),
    eventsB: requireNumber(m, 'events_b', p),
    eventsEqual: requireNumber(m, 'events_equal', p),
    eventMismatches: requireArray(m, 'event_mismatches', p).length,
    breathingA: requireNumber(m, 'breathing_a', p),
    breathingIdentical: requireNumber(m, 'breathing_identical', p),
    breathingMaxAbsDiffBpm: requireNumber(m, 'breathing_max_abs_diff_bpm', p),
    robotMaxPositionDiffM: requireNumber(m, 'robot_max_position_diff_m', p),
  };
}

export function parseSummary(data: unknown): QnxSummary {
  if (!isObject(data)) throw invalid('summary.json is not an object');
  const open = requireObject(data, 'openLoop', '');
  const o = 'openLoop.';
  return {
    openLoop: {
      pass: bool(open, 'pass', o),
      sameInput: bool(open, 'sameInput', o),
      radarEstimates: requireNumber(open, 'radarEstimates', o),
      radarIdentical: requireNumber(open, 'radarIdentical', o),
      eventsIdentical: requireNumber(open, 'eventsIdentical', o),
      eventsUnmatched: requireNumber(open, 'eventsUnmatched', o),
      modeChanges: requireNumber(open, 'modeChanges', o),
      modesEqual: bool(open, 'modesEqual', o),
    },
    closedLoop: data.closedLoop === null ? null : parseClosedLoop(data.closedLoop, 'closedLoop.'),
    qnx: parseOsTiming(requireObject(data, 'qnx', ''), 'qnx.'),
    linux: parseOsTiming(requireObject(data, 'linux', ''), 'linux.'),
    messagePassing: objects(data, 'messagePassing', '').map((b, i) => ({
      node: str(b, 'node', `messagePassing[${i}].`),
      payloadBytes: requireNumber(b, 'payloadBytes', `messagePassing[${i}].`),
      roundTrip: parseTiming(requireObject(b, 'roundTrip', `messagePassing[${i}].`), `messagePassing[${i}].roundTrip.`),
    })),
    notes: requireArray(data, 'notes', '').map(String),
  };
}

export function parseProcesses(data: unknown): QnxProcesses {
  if (!isObject(data)) throw invalid('processes.json is not an object');
  const hogs = requireObject(data, 'hogs', '');
  const names = requireObject(data, 'names', '');
  const protocol = requireObject(data, 'protocol', '');
  return {
    os: str(data, 'os', ''),
    vcpus: requireNumber(data, 'vcpus', ''),
    hogs: {
      iterations: requireNumber(hogs, 'iterations', 'hogs.'),
      sampleS: requireNumber(hogs, 'sampleS', 'hogs.'),
      samples: requireNumber(hogs, 'samples', 'hogs.'),
    },
    names: Object.fromEntries(Object.keys(names).map((k) => [k, str(names, k, 'names.')])),
    protocol: Object.fromEntries(
      Object.keys(protocol).map((k) => [
        k,
        objects(protocol, k, 'protocol.').map((v, i) => ({
          name: str(v, 'name', `protocol.${k}[${i}].`),
          doc: str(v, 'doc', `protocol.${k}[${i}].`),
        })),
      ]),
    ),
    processes: objects(data, 'processes', '').map((p, i) => {
      const path = `processes[${i}].`;
      return {
        binary: str(p, 'binary', path),
        pid: requireNumber(p, 'pid', path),
        priority: str(p, 'priority', path),
        registeredName: strOrNull(p, 'registeredName', path),
        nameConst: strOrNull(p, 'nameConst', path),
        listen: strOrNull(p, 'listen', path),
        purpose: str(p, 'purpose', path),
        cpu: objects(p, 'cpu', path).map((c) => ({
          msec: requireNumber(c, 'msec', `${path}cpu.`),
          sysPct: requireNumber(c, 'sysPct', `${path}cpu.`),
          memoryK: requireNumber(c, 'memoryK', `${path}cpu.`),
        })),
        memory: objects(p, 'memory', path).map((m) => ({
          state: str(m, 'state', `${path}memory.`),
          codeK: requireNumber(m, 'codeK', `${path}memory.`),
          dataK: requireNumber(m, 'dataK', `${path}memory.`),
          stackK: requireNumber(m, 'stackK', `${path}memory.`),
          stackMaxK: requireNumber(m, 'stackMaxK', `${path}memory.`),
          heapK: requireNumber(m, 'heapK', `${path}memory.`),
        })),
      };
    }),
  };
}

function lane(o: JsonObject, key: 'qnx' | 'linux'): EventLane {
  const l = requireObject(o, key, '');
  return {
    os: str(l, 'os', `${key}.`),
    events: objects(l, 'events', `${key}.`).map((e, i) => {
      const path = `${key}.events[${i}].`;
      return {
        t: requireNumber(e, 't', path),
        kind: str(e, 'kind', path),
        severity: str(e, 'severity', path),
        source: str(e, 'source', path),
        message: str(e, 'message', path),
      };
    }),
  };
}

export function parseEvents(data: unknown): RunEvents {
  if (!isObject(data)) throw invalid('events.json is not an object');
  const durationS = requireNumber(data, 'durationS', '');
  if (!(durationS > 0)) throw invalid(`events.json: "durationS" is ${durationS}, not a length`);
  const events = { durationS, qnx: lane(data, 'qnx'), linux: lane(data, 'linux') };
  for (const key of ['qnx', 'linux'] as const) {
    events[key].events.forEach((e, i) => {
      if (e.t < 0 || e.t > durationS) {
        throw invalid(`events.json: "${key}.events[${i}].t" is ${e.t} s, outside the ${durationS} s run`);
      }
    });
  }
  return events;
}

export function parseCalls(data: unknown): QnxCalls {
  if (!isObject(data)) throw invalid('calls.json is not an object');
  if (data.timestamps !== null) throw invalid('calls.json: per-call timestamps are not supported yet');
  return {
    bus: str(data, 'bus', ''),
    os: str(data, 'os', ''),
    timestamps: false,
    links: objects(data, 'links', '').map((l, i) => {
      const path = `links[${i}].`;
      const link: TimedLink = {
        link: str(l, 'link', path),
        nodeConst: str(l, 'nodeConst', path),
        request: str(l, 'request', path),
        run: str(l, 'run', path),
        count: requireNumber(l, 'count', path),
        ratePerS: requireNumber(l, 'ratePerS', path),
        rateSource: str(l, 'rateSource', path),
        roundTripUs: numbers(l, 'roundTripUs', path),
        handlerUs: numbers(l, 'handlerUs', path),
      };
      if (link.roundTripUs.length !== link.count || link.handlerUs.length !== link.count) {
        throw invalid(`${path}count does not match the timings`);
      }
      if (link.ratePerS <= 0) throw invalid(`${path}ratePerS must be positive`);
      return link;
    }),
  };
}
