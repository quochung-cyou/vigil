/**
 * What the System page shows, derived from the QNX evidence only: per
 * process timings, CPU and memory; per link the request type, the rate the
 * run replayed (a schedule, not a measurement: the run kept no per-call
 * timestamps) and the measured round trip; the cross-OS checks; which product
 * processes ran on QNX (their request was carried in the recorded run), which
 * are built for QNX but were not exercised, and which are still planned. Pure.
 */
import type { DeviceSpec } from '@/data/contract';
import { deviceRole, type DeviceRole } from '@/data/devices/deviceIds';
import type {
  ClosedLoopReport,
  QnxEvidence,
  QnxProcess,
  TimedLink,
  TimingStats,
} from './qnxEvidence';

/** Shown next to every timing measured on QNX: where it ran. */
export const QEMU_TIMING_NOTE = 'QEMU TCG (emulated)';

/** summary.json timing keys per node (names.rs constant): handler time and gateway round trip. */
const TIMING_KEYS: Record<string, { handler: string; roundTrip: string }> = {
  CEILING: { handler: 'radar_node', roundTrip: 'radar_ipc' },
  CARE: { handler: 'care_node', roundTrip: 'care_ipc' },
  ROBOT: { handler: 'robot_node', roundTrip: 'robot_ipc' },
};

/** Requests the recorded QNX run actually carried (calls.json links with calls). */
export function observedRequests(e: QnxEvidence): ReadonlySet<string> {
  return new Set(e.calls.links.filter((l) => l.count > 0).map((l) => l.request));
}

/** How a link's calls-per-second may be called: only per-call timestamps make it a measurement. */
export function rateKind(e: QnxEvidence): 'measured' | 'scheduled' {
  return e.calls.timestamps ? 'measured' : 'scheduled';
}

export interface ProcessRow {
  binary: string;
  /** Registered name (vigil-care …) or the binary for the gateway. */
  name: string;
  purpose: string;
  handler: TimingStats | null;
  roundTrip: TimingStats | null;
  /** Highest share of one CPU in any hogs sample, %. */
  cpuPeakPct: number;
  cpuSamples: number;
  /** Highest hogs MEMORY, KiB. */
  memoryPeakK: number;
  /** Code, data, heap and stack of the last pidin sample, KiB. */
  codeK: number;
  dataK: number;
  heapK: number;
  stackK: number;
}

export function processName(p: QnxProcess): string {
  return p.registeredName ?? p.binary;
}

export function processRows(e: QnxEvidence): ProcessRow[] {
  return e.processes.processes.map((p) => {
    const keys = p.nameConst ? TIMING_KEYS[p.nameConst] : undefined;
    const last = p.memory[p.memory.length - 1];
    return {
      binary: p.binary,
      name: processName(p),
      purpose: p.purpose,
      handler: keys ? (e.summary.qnx.timing[keys.handler] ?? null) : null,
      roundTrip: keys ? (e.summary.qnx.timing[keys.roundTrip] ?? null) : null,
      cpuPeakPct: Math.max(0, ...p.cpu.map((c) => c.sysPct)),
      cpuSamples: p.cpu.length,
      memoryPeakK: Math.max(0, ...p.cpu.map((c) => c.memoryK)),
      codeK: last?.codeK ?? 0,
      dataK: last?.dataK ?? 0,
      heapK: last?.heapK ?? 0,
      stackK: last?.stackK ?? 0,
    };
  });
}

export interface LinkRow {
  /** The node process at the far end of the gateway. */
  process: QnxProcess;
  timed: TimedLink;
  /** Every request and reply type of the pair (msg.rs). */
  requests: string[];
  replies: string[];
  roundTrip: TimingStats;
  handler: TimingStats;
}

/** Protocol enum names per node constant (msg.rs). */
const PROTOCOL: Record<string, { req: string; rep: string }> = {
  CEILING: { req: 'CeilingReq', rep: 'CeilingRep' },
  CARE: { req: 'CareReq', rep: 'CareRep' },
  ROBOT: { req: 'RobotReq', rep: 'RobotRep' },
};

export function linkRows(e: QnxEvidence): LinkRow[] {
  return e.calls.links.map((timed) => {
    const process = e.processes.processes.find((p) => p.nameConst === timed.nodeConst);
    const keys = TIMING_KEYS[timed.nodeConst];
    const enums = PROTOCOL[timed.nodeConst];
    const roundTrip = keys ? e.summary.qnx.timing[keys.roundTrip] : undefined;
    const handler = keys ? e.summary.qnx.timing[keys.handler] : undefined;
    if (!process || !enums || !roundTrip || !handler) {
      throw new Error(`QNX evidence: no process or timing for ${timed.link}`);
    }
    const names = (key: string) => (e.processes.protocol[key] ?? []).map((v) => v.name);
    return {
      process,
      timed,
      requests: names(enums.req),
      replies: names(enums.rep),
      roundTrip,
      handler,
    };
  });
}

/** The host ↔ gateway protocol (HostReq / HostRep). */
export function hostProtocol(e: QnxEvidence): { requests: string[]; replies: string[] } {
  const names = (key: string) => (e.processes.protocol[key] ?? []).map((v) => v.name);
  return { requests: names('HostReq'), replies: names('HostRep') };
}

export type CheckStatus = 'identical' | 'differs';

export interface CheckFact {
  label: string;
  value: string;
}

export interface CrossOsCheck {
  id: 'open-loop' | 'closed-loop-linux-ipc' | 'closed-loop-qnx';
  title: string;
  /** What is compared with what. */
  compares: string;
  status: CheckStatus;
  facts: CheckFact[];
}

function closedLoopFacts(r: ClosedLoopReport): CheckFact[] {
  return [
    { label: 'Events', value: `${r.eventsEqual}/${Math.max(r.eventsA, r.eventsB)} identical` },
    { label: 'Breathing', value: `${r.breathingIdentical}/${r.breathingA} identical` },
    {
      label: 'Perception',
      value: `${r.perceptionFrames} frames, ${r.perceivedStateMismatches} state mismatches`,
    },
    { label: 'Robot path', value: `max difference ${r.robotMaxPositionDiffM} m` },
    { label: 'World', value: `${r.durationS} s, ${r.framesCompared} frames compared` },
  ];
}

function closedLoopStatus(r: ClosedLoopReport): CheckStatus {
  const identical =
    r.pass &&
    r.eventMismatches === 0 &&
    r.eventsEqual === r.eventsA &&
    r.eventsA === r.eventsB &&
    r.breathingIdentical === r.breathingA &&
    r.perceivedStateMismatches === 0 &&
    r.robotMaxPositionDiffM === 0;
  return identical ? 'identical' : 'differs';
}

export function crossOsChecks(e: QnxEvidence): CrossOsCheck[] {
  const o = e.summary.openLoop;
  const events = o.eventsIdentical + o.eventsUnmatched;
  const openIdentical =
    o.pass &&
    o.sameInput &&
    o.radarIdentical === o.radarEstimates &&
    o.eventsUnmatched === 0 &&
    o.modesEqual;
  const qnx = e.summary.closedLoop;
  return [
    {
      id: 'open-loop',
      title: 'Open loop',
      compares:
        `true states replayed: the night recording's resident states, walker and robot poses, ` +
        `and identical radar IQ, in-process on Linux vs node processes on ${e.summary.qnx.os}`,
      status: openIdentical ? 'identical' : 'differs',
      facts: [
        { label: 'Radar', value: `${o.radarIdentical}/${o.radarEstimates} estimates identical` },
        { label: 'Events', value: `${o.eventsIdentical}/${events} identical` },
        {
          label: 'Robot modes',
          value: `${o.modeChanges} changes, ${o.modesEqual ? 'equal' : 'different'}`,
        },
        {
          label: 'Input',
          value: `${o.sameInput ? 'same recording (sha256 pinned)' : 'different recordings'}; true states, not the Twin's perception-driven events`,
        },
      ],
    },
    {
      id: 'closed-loop-linux-ipc',
      title: 'Closed loop over Linux IPC',
      compares: `the first ${e.linuxIpc.durationS} s of the whole world: product in-process vs node processes on ${e.linuxIpc.nodesOs}`,
      status: closedLoopStatus(e.linuxIpc),
      facts: closedLoopFacts(e.linuxIpc),
    },
    // The closed loop on QNX, when the evidence has its result.
    ...(qnx
      ? [
          {
            id: 'closed-loop-qnx' as const,
            title: 'Closed loop on QNX',
            compares: `the first ${qnx.durationS} s of the whole world: product in-process vs node processes on QNX`,
            status: closedLoopStatus(qnx),
            facts: closedLoopFacts(qnx),
          },
        ]
      : []),
  ];
}

/**
 * Which QNX node process carries each product process of the device spec,
 * and by which request (msg.rs), per device role ('*': any device; any
 * apartment's room node or robot is the same product). vigil-ipc is QNX native
 * message passing itself, which the gateway uses to reach every node.
 */
interface Carrier {
  nameConst: string | null;
  binary: string | null;
  request: string | null;
}
const SERVED_BY: Record<string, Partial<Record<DeviceRole | '*', Carrier>>> = {
  'vigil-radar': {
    'ceiling-node': { nameConst: 'CEILING', binary: null, request: 'CeilingReq::Radar' },
    robot: { nameConst: 'ROBOT', binary: null, request: 'RobotReq::Radar' },
  },
  'vigil-perception': {
    'ceiling-node': { nameConst: 'CEILING', binary: null, request: 'CeilingReq::Camera' },
  },
  'vigil-care': { '*': { nameConst: 'CARE', binary: null, request: 'CareReq::Observe' } },
  'vigil-robot': { '*': { nameConst: 'ROBOT', binary: null, request: 'RobotReq::Tick' } },
  'vigil-nav': { '*': { nameConst: 'ROBOT', binary: null, request: 'RobotReq::Tick' } },
  'vigil-ipc': { '*': { nameConst: null, binary: 'gateway', request: null } },
};

export interface ProductProcess {
  deviceId: string;
  deviceName: string;
  name: string;
  purpose: string;
  /** The QNX node process built to serve it (its request exists in msg.rs), or null. */
  builtIn: QnxProcess | null;
  /** That process, only if the recorded QNX run carried its request; else null. */
  runsIn: QnxProcess | null;
  /** The request that serves it ("CeilingReq::Camera"), or null (vigil-ipc is the bus itself). */
  request: string | null;
  /** What of it is still planned (its "(planned)" purpose, or all of it when not built), or null. */
  planned: string | null;
}

const PLANNED = /\s*\(planned\)\s*/i;

function carrier(
  e: QnxEvidence,
  deviceId: string,
  name: string,
): { proc: QnxProcess; request: string | null } | null {
  const byDevice = SERVED_BY[name];
  const role = deviceRole(deviceId);
  const s = (role ? byDevice?.[role] : undefined) ?? byDevice?.['*'];
  if (!s) return null;
  const proc = e.processes.processes.find((p) =>
    s.binary ? p.binary === s.binary : p.nameConst === s.nameConst,
  );
  if (!proc) return null;
  if (s.request) {
    const [enumName, variant] = s.request.split('::') as [string, string];
    if (!(e.processes.protocol[enumName] ?? []).some((v) => v.name === variant)) return null;
  }
  return { proc, request: s.request };
}

/**
 * Every process of every device: the QNX process built to serve it, whether the
 * recorded run exercised it there (its request carried; the bus itself whenever any
 * call was), and what is still planned.
 */
export function productProcesses(e: QnxEvidence, devices: readonly DeviceSpec[]): ProductProcess[] {
  const observed = observedRequests(e);
  return devices.flatMap((d) =>
    d.processes.map(([name, purpose]): ProductProcess => {
      const c = carrier(e, d.id, name);
      const ran = c !== null && (c.request === null ? observed.size > 0 : observed.has(c.request));
      const isPlanned = PLANNED.test(purpose);
      return {
        deviceId: d.id,
        deviceName: d.name,
        name,
        purpose: purpose.replace(PLANNED, ' ').trim(),
        builtIn: c?.proc ?? null,
        runsIn: ran ? (c?.proc ?? null) : null,
        request: c?.request ?? null,
        planned: isPlanned || !c ? purpose.replace(PLANNED, ' ').trim() : null,
      };
    }),
  );
}

/** Round trip → 0 (≤ 100 µs) … 1 (≥ 10 ms) on a log scale, for the message colour. */
export const ROUND_TRIP_SCALE_US = [100, 10_000] as const;
export function roundTripLevel(us: number): number {
  const [lo, hi] = ROUND_TRIP_SCALE_US;
  const v = (Math.log10(Math.max(us, 1)) - Math.log10(lo)) / (Math.log10(hi) - Math.log10(lo));
  return Math.min(1, Math.max(0, v));
}

/** One call in flight: which recorded call (index into the link's timings) and how far along. */
export interface InFlight {
  call: number;
  /** 0 … 1 over the whole request + reply trip. */
  progress: number;
}

/** Calls in flight at once on a link: one every 1/rate s, each on screen for travelS. */
export function slotsFor(ratePerS: number, travelS: number): number {
  return Math.ceil(ratePerS * travelS) + 1;
}

/**
 * Slot `j` of a link at page time t: the call emitted j emissions ago (calls
 * leave at the link's scheduled rate, in recorded order, looping over the record).
 * Writes into `out` and returns false when that slot is empty.
 */
export function inFlight(
  ratePerS: number,
  count: number,
  travelS: number,
  tS: number,
  j: number,
  out: InFlight,
): boolean {
  const k = Math.floor(tS * ratePerS) - j;
  if (k < 0 || count <= 0) return false;
  const progress = (tS - k / ratePerS) / travelS;
  if (progress < 0 || progress >= 1) return false;
  out.call = k % count;
  out.progress = progress;
  return true;
}

/** Median of a sequence (for checking the published timings against the summary). */
export function median(values: Float32Array): number {
  const sorted = Float64Array.from(values).sort();
  const n = sorted.length;
  if (n === 0) return Number.NaN;
  const mid = Math.floor(n / 2);
  return n % 2
    ? (sorted[mid] as number)
    : ((sorted[mid - 1] as number) + (sorted[mid] as number)) / 2;
}
