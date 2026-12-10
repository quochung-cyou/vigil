/**
 * The software on the hardware, from the evidence only:
 *  - every process of the room node and the robot, on the SoC that runs it
 *    and on the CPUs the supervisor plan pins it to (supervisor_rcu.json, a
 *    design [D]), with its state (ran on QNX, built and run on Linux only,
 *    or planned: componentState, from the README status table and the QNX
 *    evidence) and what QNX measured for it (hogs CPU share, memory, handler
 *    and round-trip times; QNX 8.0 in QEMU TCG, not the target);
 *  - the device spec's components each process carries, and those no
 *    process carries (ghosts);
 *  - every recorded call stream (calls.json) with the physical path its
 *    data takes in the product: radar cable, board traces, the die, the
 *    Wi-Fi hop to the robot. Each leg says whether the recorded run had it:
 *    the run was one QEMU VM fed by the simulator over TCP, so only the
 *    MsgSend → MsgReply on the die was measured;
 *  - the paths that carry no recorded calls yet (E-Call, camera, uplink).
 * Pure: the scene resolves the anchors to world positions.
 */
import type { DeviceSpec } from '@/data/contract';
import { deviceRole, type DeviceRole } from '@/data/devices/deviceIds';
import type { SupervisedProcess } from '@/data/devices/devicesEvidence';
import { processRows, productProcesses, QEMU_TIMING_NOTE, type ProcessRow } from '@/data/qnx/qnxDerive';
import type { QnxEvidence, TimingStats } from '@/data/qnx/qnxEvidence';
import { componentState, type ComponentState, type StatusSource } from './componentState';
import type { HardwareId } from './systemHardware';

/** The computers that run QNX processes. */
export type ComputeId = 'room-node' | 'robot';

/** A device-spec component carried inside a process (vigil-radar inside ceiling-node). */
export interface Hosted {
  name: string;
  purpose: string;
  state: ComponentState;
}

export interface SocProcess {
  /** Binary (QNX run) or plan name. */
  id: string;
  /** Service name it registers (vigil-care …), or the binary. */
  name: string;
  computer: ComputeId;
  /** CPUs from the supervisor plan [D]; null: no CPU plan for this computer yet. */
  cpus: number[] | null;
  /** "45 FIFO", or null without a plan. */
  schedule: string | null;
  critical: boolean;
  /** Why the plan puts it there [D], or the process's purpose. */
  why: string;
  /** Ran on QNX, built and run on Linux only, or planned (README status + QNX evidence). */
  state: ComponentState;
  /** The crate that builds it and its README status, when there is one. */
  crate: string | null;
  statusText: string | null;
  /** Device-spec components it carries, each with its own state. */
  hosts: Hosted[];
  /** Highest share of one emulated CPU in a hogs sample, % (QEMU TCG); null without a QNX run. */
  cpuPeakPct: number | null;
  /** Highest hogs memory, KiB. */
  memoryK: number | null;
  handler: TimingStats | null;
  roundTrip: TimingStats | null;
  /** Where the placement comes from. */
  source: string;
}

/** A device-spec component no process carries: drawn as a ghost above its computer's die. */
export interface Unhosted {
  computer: ComputeId;
  name: string;
  purpose: string;
  state: ComponentState;
  statusText: string | null;
}

/** A point on the hardware: a part of a device, or a process tile on its SoC. */
export type Anchor =
  | { kind: 'part'; device: HardwareId; part: string }
  | { kind: 'process'; computer: ComputeId; process: string };

export type LegKind = 'cable' | 'trace' | 'die' | 'radio';

export interface Leg {
  kind: LegKind;
  from: Anchor;
  to: Anchor;
  /** Bus or medium ("SPI0", "Wi-Fi", "MsgSend → MsgReply"). */
  medium: string;
  /** Whether the recorded QNX run had this leg (only the die hop was measured). */
  inRun: boolean;
}

export interface Flow {
  id: string;
  /** "CeilingReq::Radar". */
  request: string;
  /** Index into calls.links when its calls were recorded and timed, else null. */
  timed: number | null;
  /** The process that handles it. */
  to: string;
  legs: Leg[];
  /** What of the path the recorded run had, in words. */
  note: string;
}

export interface SystemModel {
  processes: SocProcess[];
  /** Device-spec components that no process carries. */
  unhosted: Unhosted[];
  flows: Flow[];
}

/**
 * The supervisor itself is not in its plan: the image's startup starts it as
 * `on --critical -p 60f -C 3 vigil-supervisor` [D]
 * (code/crates/vigil-supervisor/src/bin/vigil-supervisor.rs, SUPERVISOR.md).
 */
export const SUPERVISOR_PROCESS = {
  name: 'vigil-supervisor',
  cpus: [3],
  schedule: '60 FIFO',
  source: 'image startup `on --critical -p 60f -C 3` (vigil-supervisor.rs) [D]',
  why: 'Watchdog: starts every process of its plan at its priority and CPUs, checks liveness, restarts failures',
} as const;

const PLAN_SOURCE = 'supervisor plan (code/crates/vigil-supervisor/plans/rcu.json) [D]';

const COMPUTER_OF_ROLE: Readonly<Record<DeviceRole, ComputeId>> = {
  'ceiling-node': 'room-node',
  robot: 'robot',
};

/** Device spec id (any apartment's) → the computer of the stage, if it is one. */
export function computerOfDevice(deviceId: string): ComputeId | undefined {
  const role = deviceRole(deviceId);
  return role ? COMPUTER_OF_ROLE[role] : undefined;
}

/** QNX message passing itself (vigil-ipc) is the bus every process uses, not a component one carries. */
const BUS = 'vigil-ipc';

function schedule(p: SupervisedProcess): string {
  return `${p.priority} ${p.policy.toUpperCase()}`;
}

function measured(row: ProcessRow | undefined) {
  return row
    ? { cpuPeakPct: row.cpuPeakPct, memoryK: row.memoryPeakK, handler: row.handler, roundTrip: row.roundTrip }
    : { cpuPeakPct: null, memoryK: null, handler: null, roundTrip: null };
}

export function systemProcesses(
  e: QnxEvidence,
  plan: readonly SupervisedProcess[],
  devices: readonly DeviceSpec[],
  status: StatusSource,
): { processes: SocProcess[]; unhosted: Unhosted[] } {
  const rows = processRows(e);
  const product = productProcesses(e, devices);
  const hostsOf = (binary: string, computer: ComputeId): Hosted[] =>
    product
      .filter((x) => x.builtIn?.binary === binary && computerOfDevice(x.deviceId) === computer && x.name !== BUS)
      .map((x) => ({
        name: x.name,
        purpose: x.purpose,
        state: componentState(x.name, x.runsIn !== null, status).state,
      }));
  const stateOf = (name: string, row: ProcessRow | undefined) => {
    const s = componentState(name, row !== undefined, status);
    return { state: s.state, crate: s.crate, statusText: s.status };
  };
  const out: SocProcess[] = [];
  // The room node: every process its supervisor starts, plus the supervisor.
  for (const p of plan) {
    const row = rows.find((r) => r.binary === p.name);
    out.push({
      id: p.name,
      name: row?.name ?? p.name,
      computer: 'room-node',
      cpus: p.cpus,
      schedule: schedule(p),
      critical: p.critical,
      why: p.rationale.replace(/^\[D\]\s*/, ''),
      source: PLAN_SOURCE,
      hosts: hostsOf(p.name, 'room-node'),
      ...stateOf(p.name, row),
      ...measured(row),
    });
  }
  out.push({
    id: SUPERVISOR_PROCESS.name,
    name: SUPERVISOR_PROCESS.name,
    computer: 'room-node',
    cpus: [...SUPERVISOR_PROCESS.cpus],
    schedule: SUPERVISOR_PROCESS.schedule,
    critical: true,
    why: SUPERVISOR_PROCESS.why,
    source: SUPERVISOR_PROCESS.source,
    hosts: [],
    ...stateOf(SUPERVISOR_PROCESS.name, undefined),
    ...measured(undefined),
  });
  // QNX processes of the run that no plan starts (the robot's, and the room node's gateway), on the
  // computer whose components they carry.
  for (const row of rows) {
    if (out.some((p) => p.id === row.binary)) continue;
    const served = product.find((x) => x.builtIn?.binary === row.binary);
    const computer = served ? computerOfDevice(served.deviceId) : undefined;
    if (!computer) continue;
    out.push({
      id: row.binary,
      name: row.name,
      computer,
      cpus: null,
      schedule: null,
      critical: false,
      why: row.purpose,
      // A process of the run that no supervisor plan starts: the QNX image's startup in the HIL
      // run launched it (code/tools/qnx/hil.sh), with no CPU pinning.
      source: 'started by the QNX HIL image',
      hosts: hostsOf(row.binary, computer),
      ...stateOf(row.binary, row),
      ...measured(row),
    });
  }
  // Device-spec components that no process above carries or is.
  const named = new Set(out.flatMap((p) => [p.id, p.name, ...p.hosts.map((h) => h.name)]));
  const unhosted: Unhosted[] = [];
  for (const x of product) {
    const computer = computerOfDevice(x.deviceId);
    if (!computer || x.name === BUS || x.builtIn || named.has(x.name)) continue;
    if (unhosted.some((u) => u.computer === computer && u.name === x.name)) continue;
    const s = componentState(x.name, false, status);
    unhosted.push({ computer, name: x.name, purpose: x.purpose, state: s.state, statusText: s.status });
  }
  return { processes: out, unhosted };
}

const part = (device: HardwareId, id: string): Anchor => ({ kind: 'part', device, part: id });
const proc = (computer: ComputeId, process: string): Anchor => ({ kind: 'process', computer, process });

const RUN_NOTE =
  'The recorded run was one QEMU VM fed by vigil-hil over TCP: the gateway sent every call, ' +
  `and the measured span is this MsgSend → MsgReply on the die, in ${QEMU_TIMING_NOTE}.`;

/** The product path of each recorded request type, from the sensor to the process that handles it. */
const PATHS: Record<string, { to: string; legs: Leg[]; note: string }> = {
  'CeilingReq::Radar': {
    to: 'ceiling-node',
    legs: [
      { kind: 'cable', from: part('ceiling-radar', 'xm125'), to: part('room-node', 'pi5.gpio'), medium: 'RS-485 cable along the ceiling (RP1 UART0)', inRun: false },
      { kind: 'trace', from: part('room-node', 'pi5.gpio'), to: part('room-node', 'pi5.soc'), medium: 'UART0 board traces', inRun: false },
      { kind: 'die', from: proc('room-node', 'gateway'), to: proc('room-node', 'ceiling-node'), medium: 'MsgSend → MsgReply', inRun: true },
    ],
    note: `Radar frames from the A121 above the bed. ${RUN_NOTE}`,
  },
  'CareReq::Observe': {
    to: 'care-node',
    legs: [
      { kind: 'die', from: proc('room-node', 'gateway'), to: proc('room-node', 'care-node'), medium: 'MsgSend → MsgReply', inRun: true },
    ],
    note: `What the room node observed, into the care rules on the alarm-path CPU. ${RUN_NOTE}`,
  },
  'RobotReq::Tick': {
    to: 'robot-node',
    legs: [
      { kind: 'die', from: proc('room-node', 'gateway'), to: part('room-node', 'pi5.soc'), medium: 'MsgSend', inRun: true },
      { kind: 'trace', from: part('room-node', 'pi5.soc'), to: part('room-node', 'pi5.wireless'), medium: 'SDIO board traces', inRun: false },
      { kind: 'radio', from: part('room-node', 'pi5.wireless'), to: part('robot-compute', 'pi5.wireless'), medium: 'Wi-Fi', inRun: false },
      { kind: 'trace', from: part('robot-compute', 'pi5.wireless'), to: part('robot-compute', 'pi5.soc'), medium: 'SDIO board traces', inRun: false },
      { kind: 'die', from: part('robot-compute', 'pi5.soc'), to: proc('robot', 'robot-node'), medium: 'MsgReceive', inRun: true },
    ],
    note:
      'The mission tick to the robot over Wi-Fi in the product. In the recorded run the gateway and ' +
      `robot-node were processes of one QEMU VM, and the measured span is the round trip inside it, in ${QEMU_TIMING_NOTE}.`,
  },
};

/** Paths with no recorded calls on QNX: drawn without messages (each end's state is its process's). */
const UNTIMED: Flow[] = [
  {
    id: 'ecall',
    request: 'E-Call frame (869 MHz, AES-128-CCM)',
    timed: null,
    to: 'vigil-ecall',
    legs: [
      { kind: 'radio', from: part('pendant', 'cc1312r.cc1312r'), to: part('room-node', 'receiver.cc1312r'), medium: '869.225 MHz', inRun: false },
      { kind: 'cable', from: part('room-node', 'receiver.cc1312r'), to: part('room-node', 'pi5.gpio'), medium: 'UART', inRun: false },
      { kind: 'trace', from: part('room-node', 'pi5.gpio'), to: part('room-node', 'pi5.soc'), medium: 'UART board traces', inRun: false },
      { kind: 'die', from: part('room-node', 'pi5.soc'), to: proc('room-node', 'vigil-ecall'), medium: 'resource manager read', inRun: false },
    ],
    note: "The resident's call from the pendant, over 869 MHz to the receiver on the room node's UART.",
  },
  {
    id: 'camera',
    request: 'CeilingReq::Camera',
    timed: null,
    to: 'ceiling-node',
    legs: [
      { kind: 'cable', from: part('room-node', 'camera'), to: part('room-node', 'pi5.csi0'), medium: 'CSI-2 ribbon', inRun: false },
      { kind: 'trace', from: part('room-node', 'pi5.csi0'), to: part('room-node', 'pi5.soc'), medium: 'MIPI board traces', inRun: false },
      { kind: 'die', from: part('room-node', 'pi5.soc'), to: proc('room-node', 'ceiling-node'), medium: 'MsgSend', inRun: false },
    ],
    note: 'Camera frames into perception; the closed loops carried them (Cross-OS checks).',
  },
  {
    id: 'uplink',
    request: 'vigil-uplink: HTTPS to Vigil Cloud',
    timed: null,
    to: 'vigil-uplink',
    legs: [
      { kind: 'die', from: proc('room-node', 'vigil-uplink'), to: part('room-node', 'pi5.soc'), medium: 'socket', inRun: false },
      { kind: 'trace', from: part('room-node', 'pi5.soc'), to: part('room-node', 'pi5.wireless'), medium: 'SDIO board traces', inRun: false },
    ],
    note: "Store-and-forward of the room's outputs to Vigil Cloud over the site Wi-Fi.",
  },
];

export function systemFlows(e: QnxEvidence): Flow[] {
  const timed = e.calls.links.flatMap((link, i): Flow[] => {
    const path = PATHS[link.request];
    return path ? [{ id: link.link, request: link.request, timed: i, ...path }] : [];
  });
  return [...timed, ...UNTIMED];
}

export function systemModel(
  e: QnxEvidence,
  plan: readonly SupervisedProcess[],
  devices: readonly DeviceSpec[],
  status: StatusSource,
): SystemModel {
  return { ...systemProcesses(e, plan, devices, status), flows: systemFlows(e) };
}

/** The recorded request types with no product path here (a new request would need one). */
export function unmappedRequests(e: QnxEvidence): string[] {
  return e.calls.links.map((l) => l.request).filter((r) => !PATHS[r]);
}
