import { Euler, Vector3 } from 'three';
import { describe, expect, it } from 'vitest';
import type { HardwareExport, Recording } from '@/data/contract';
import { parseFieldMeta, parseSupervisorPlan } from '@/data/devices/devicesEvidence';
import {
  parseCalls,
  parseClosedLoop,
  parseEvents,
  parseProcesses,
  parseSummary,
  type QnxEvidence,
} from '@/data/qnx/qnxEvidence';
import { parseCeilingRadar } from '@/data/radar/ceilingRadar';
import { parseAssembly } from '@/data/hardware/assembly';
import { inlineGlb } from '@/data/hardware/cadGlb.fixture';
import { alongPolyline, CABLE_DROP_M, legAt, legRoute, polylineLength } from '@/scene/system/flowPath';
import { jsonAsset } from '@/test/fixtures';
import nightUrl from '../../../../fixtures/recordings/wing_night_apt-1.json.gz?inline';
import radarText from '../../../public/radar/ceiling_radar.json?raw';
import robotText from '../../../public/hardware/robot.json?raw';
import assemblyText from '../../../public/hardware/assembly.json?raw';
import roomNodeGlb from '../../../public/hardware/cad/room-node.glb?inline';
import ceilingRadarGlb from '../../../public/hardware/cad/ceiling-radar.glb?inline';
import robotGlb from '../../../public/hardware/cad/robot.glb?inline';
import pendantGlb from '../../../public/hardware/cad/pendant.glb?inline';
import fieldText from '../../../public/devices/ecall_field.json?raw';
import supervisorText from '../../../public/devices/supervisor_rcu.json?raw';
import callsText from '../../../public/qnx/calls.json?raw';
import linuxIpcText from '../../../public/qnx/closed_loop_linux_ipc_report.json?raw';
import processesText from '../../../public/qnx/processes.json?raw';
import summaryText from '../../../public/qnx/summary.json?raw';
import eventsText from '../../../public/qnx/events.json?raw';
import type { StatusSource } from './componentState';
import { benchLines, decadeRange, eventPairs, laneAxis, logHistogram } from './systemCharts';
import { coreTiles, socLayout } from './socLayout';
import { facingAzimuth, FOCUS, FOCUS_IDS, focusNormal, focusPoints, focusTrail, inFront, within } from './systemFocus';
import { allParts, PI5_CORES, systemHardware } from './systemHardware';
import { systemModel, unmappedRequests } from './systemModel';
import { ceilingCamera, chainTo, liftedOut, partTop, robotInstall, staticInstalls } from './systemPlacement';

const evidence: QnxEvidence = {
  summary: parseSummary(JSON.parse(summaryText)),
  linuxIpc: parseClosedLoop(JSON.parse(linuxIpcText)),
  processes: parseProcesses(JSON.parse(processesText)),
  calls: parseCalls(JSON.parse(callsText)),
  events: parseEvents(JSON.parse(eventsText)),
};
/** The recording the System page reads its devices and room from (the Twin's night). */
const recording = await jsonAsset<Recording>(nightUrl);
const plan = parseSupervisorPlan(JSON.parse(supervisorText));
const receivers = parseFieldMeta(JSON.parse(fieldText)).receivers;
const radar = parseCeilingRadar(JSON.parse(radarText));
/**
 * A status table in the README's shape (the real one is read at build time and tested in
 * web/vite/componentStatus.test.ts): what is built, and which crate builds which binary.
 */
const status: StatusSource = {
  rows: [
    { area: 'Radar', status: 'built; ran on QNX 8.0', crates: ['vigil-radar', 'vigil-dsp'] },
    { area: 'Perception', status: 'built; runs in-process on Linux', crates: ['vigil-perception'] },
    { area: 'Care', status: 'built; ran on QNX', crates: ['vigil-care'] },
    { area: 'Robot', status: 'built; ran on QNX', crates: ['vigil-robot', 'vigil-nav'] },
    { area: 'Nodes', status: 'built; run as QNX processes', crates: ['vigil-nodes', 'vigil-ipc'] },
    { area: 'Safety', status: 'built and unit-tested on the host', crates: ['vigil-safety'] },
    { area: 'Audio', status: 'built; the acoustics are simulated', crates: ['vigil-audio'] },
    { area: 'E-Call', status: 'built; the radio link is simulated', crates: ['vigil-ecall'] },
    { area: 'Supervisor', status: 'built', crates: ['vigil-supervisor'] },
  ],
  binaries: {
    gateway: 'vigil-nodes',
    'ceiling-node': 'vigil-nodes',
    'care-node': 'vigil-nodes',
    'robot-node': 'vigil-nodes',
    'ecall-node': 'vigil-ecall',
    'audio-node': 'vigil-audio',
    'vigil-supervisor': 'vigil-supervisor',
  },
  crates: ['vigil-radar', 'vigil-dsp', 'vigil-perception', 'vigil-care', 'vigil-robot', 'vigil-nav', 'vigil-nodes', 'vigil-ipc', 'vigil-safety', 'vigil-audio', 'vigil-ecall', 'vigil-supervisor'],
};
const model = systemModel(evidence, plan, recording.devices, status);
const installs = staticInstalls({ layout: recording.layout, sensors: recording.sensors });
const cam = ceilingCamera(recording.sensors);
const node = installs['room-node'].position;
const hwDevices = (JSON.parse(robotText) as HardwareExport).devices;
const assembly = parseAssembly(JSON.parse(assemblyText));
// The device GLBs the page draws, decoded as the hardware store decodes them.
const scenes = {
  'room-node': await inlineGlb(roomNodeGlb),
  'ceiling-radar': await inlineGlb(ceilingRadarGlb),
  robot: await inlineGlb(robotGlb),
  pendant: await inlineGlb(pendantGlb),
};
const hardware = systemHardware(assembly, scenes);

describe('chips from the hardware CAD', () => {
  it('names the product chips the vigil-hw device records name, not what a recording had', () => {
    const labels = Object.values(hardware).flatMap((d) => allParts(d.parts).map((p) => p.label));
    for (const chip of ['Raspberry Pi 5', 'BCM2712', 'TMS570LC4357', 'CC1312R', 'XM125', 'A121'])
      expect(labels.some((l) => l.includes(chip)), chip).toBe(true);
    // The device records name the same chips.
    const records = hwDevices.flatMap((d) => d.chips.filter((c) => c.planned === null).map((c) => c.part)).join(' ');
    for (const chip of ['Raspberry Pi 5', 'TMS570LC4357', 'CC1312R', 'XM125', 'A121']) expect(records).toContain(chip);
    expect(labels.some((l) => l.includes('XE121') || l.includes('Hailo'))).toBe(false);
  });

  it('keeps planned SoCs out of the drawing', () => {
    const planned = hwDevices.flatMap((d) => d.chips.filter((c) => c.planned !== null).map((c) => c.part));
    expect(planned.length).toBeGreaterThan(0);
    const labels = Object.values(hardware).flatMap((d) => allParts(d.parts).map((p) => p.label));
    for (const p of planned) expect(labels.some((l) => l.includes(p))).toBe(false);
  });
});

describe('processes on their SoCs', () => {
  it('puts every process the room node supervisor starts on its planned CPUs', () => {
    for (const p of plan) {
      const s = model.processes.find((x) => x.id === p.name);
      expect(s?.computer).toBe('room-node');
      expect(s?.cpus).toEqual(p.cpus);
      expect(s?.schedule).toBe(`${p.priority} ${p.policy.toUpperCase()}`);
    }
    // The supervisor itself runs on the one CPU nothing else uses.
    const sup = model.processes.find((p) => p.id === 'vigil-supervisor');
    expect(sup?.cpus).toEqual([3]);
    expect(model.processes.filter((p) => p.cpus?.includes(3))).toHaveLength(1);
  });

  it('carries what QNX measured for each process of the run, and nothing for the rest', () => {
    for (const q of evidence.processes.processes) {
      const s = model.processes.find((x) => x.id === q.binary);
      expect(s?.state).toBe('qnx');
      expect(s?.cpuPeakPct).toBe(Math.max(...q.cpu.map((c) => c.sysPct)));
      expect(s?.memoryK).toBe(Math.max(...q.cpu.map((c) => c.memoryK)));
    }
    for (const s of model.processes.filter((p) => !evidence.processes.processes.some((q) => q.binary === p.id))) {
      expect(s.state).not.toBe('qnx');
      expect(s.cpuPeakPct).toBeNull();
      expect(s.memoryK).toBeNull();
    }
  });

  it('takes each state from the status table and the QNX run, never a hand list', () => {
    const state = (id: string) => model.processes.find((p) => p.id === id)?.state;
    // Built and in the README, but not in the QNX run: Linux only.
    expect(state('vigil-ecall')).toBe('linux');
    expect(state('vigil-audio')).toBe('linux');
    expect(state('vigil-supervisor')).toBe('linux');
    // In the supervisor plan, but no crate in the status table builds it yet.
    expect(state('vigil-uplink')).toBe('planned');
    // ceiling-node carries the radar pipeline (ran on QNX) and perception (built, not run on QNX).
    const hosts = model.processes.find((p) => p.id === 'ceiling-node')?.hosts ?? [];
    expect(hosts.find((h) => h.name === 'vigil-radar')?.state).toBe('qnx');
    expect(hosts.find((h) => h.name === 'vigil-perception')?.state).toBe('linux');
    // What no process carries: built ones are Linux only, the rest planned.
    const unhosted = (name: string) => model.unhosted.find((u) => u.name === name)?.state;
    expect(unhosted('vigil-camd')).toBe('planned');
    expect(unhosted('vigil-safety')).toBe('linux');
    expect(model.unhosted.some((u) => u.name === 'vigil-ipc')).toBe(false);
  });

  it("runs the robot's process on the robot, unpinned (no CPU plan there yet)", () => {
    const robot = model.processes.find((p) => p.id === 'robot-node');
    expect(robot?.computer).toBe('robot');
    expect(robot?.cpus).toBeNull();
  });
});

describe('recorded calls on their physical paths', () => {
  it('has a product path for every recorded request type', () => {
    expect(unmappedRequests(evidence)).toEqual([]);
    expect(model.flows.filter((f) => f.timed !== null)).toHaveLength(evidence.calls.links.length);
  });

  it('marks only the MsgSend hops on the die as part of the recorded run', () => {
    for (const f of model.flows)
      for (const leg of f.legs) {
        if (leg.inRun) expect(leg.kind).toBe('die');
        if (f.timed === null) expect(leg.inRun).toBe(false);
      }
    const radarFlow = model.flows.find((f) => f.request === 'CeilingReq::Radar');
    expect(radarFlow?.legs.map((l) => l.kind)).toEqual(['cable', 'trace', 'die']);
    const robotFlow = model.flows.find((f) => f.request === 'RobotReq::Tick');
    expect(robotFlow?.legs.some((l) => l.kind === 'radio')).toBe(true);
  });

  it('names only parts and processes that exist', () => {
    for (const f of model.flows)
      for (const leg of f.legs)
        for (const a of [leg.from, leg.to]) {
          if (a.kind === 'part') expect(() => chainTo(hardware[a.device], a.part)).not.toThrow();
          else expect(model.processes.some((p) => p.computer === a.computer && p.id === a.process)).toBe(true);
        }
  });
});

describe('the hardware', () => {
  it('cites a source for every part', () => {
    for (const d of Object.values(hardware))
      for (const p of allParts(d.parts)) {
        expect(p.source.ref.length).toBeGreaterThan(5);
        expect(p.size.every((v) => v > 0)).toBe(true);
      }
  });

  it('draws the datasheet packages at their datasheet sizes', () => {
    const size = (dev: keyof typeof hardware, id: string) => chainTo(hardware[dev], id).at(-1)?.size;
    expect(size('robot-compute', 'tms570.tms570')?.slice(0, 2)).toEqual([0.016, 0.016]);
    expect(size('room-node', 'receiver.cc1312r')?.slice(0, 2)).toEqual([0.007, 0.007]);
    expect(size('pendant', 'cc1312r.cc1312r')?.slice(0, 2)).toEqual([0.007, 0.007]);
    // The radar config the vitals model uses and the CAD's lens are the same lens.
    expect(size('ceiling-radar', 'lens')?.[0]).toBe(radar.lensDiameterM);
    expect(size('room-node', 'pi5')?.slice(0, 2)).toEqual([0.085, 0.056]);
  });

  it('keeps every Pi 5 part on the board', () => {
    const pi = chainTo(hardware['room-node'], 'pi5').at(-1);
    // vigil-hw's Pi 5 record (boards.rs) gives the PCB; the room node's copy of the board lists only its outline.
    const pcb = (assembly.devices.find((d) => d.id === 'robot')?.parts.find((p) => p.id === 'pi5')?.dims.find((d) => d.quantity === 'pcb')?.valueMm ?? NaN) / 1000;
    expect(pi?.children?.length).toBeGreaterThan(10);
    for (const c of pi?.children ?? []) {
      const r = c.kind === 'connector' ? 0.0031 : 0; // the USB and Ethernet jacks overhang 3 mm
      expect(Math.abs(c.at[0]) + c.size[0] / 2).toBeLessThanOrEqual(0.0425 + r + 1e-9);
      expect(Math.abs(c.at[1]) + c.size[1] / 2).toBeLessThanOrEqual(0.028 + 1e-9);
      // On the PCB's top face: the export's 1.6 mm board, below the 17 mm envelope's top (USB and Ethernet).
      expect(c.at[2]).toBeCloseTo(-((pi?.size[2] ?? 0) - pcb), 9);
    }
  });

  it('measures the SoC die under its lid on the CAD', () => {
    for (const dev of ['room-node', 'robot-compute'] as const) {
      const soc = chainTo(hardware[dev], 'pi5.soc').at(-1);
      expect(soc?.kind).toBe('soc');
      const die = soc?.die;
      if (!soc || !die) throw new Error(`${dev}: no die`);
      expect(die.size[0]).toBeGreaterThan(0.005);
      expect(die.size[0]).toBeLessThan(soc.size[0]);
      expect(die.size[1]).toBeLessThan(soc.size[1]);
      expect(die.topM).toBeGreaterThan(0);
      expect(die.topM).toBeLessThan(soc.size[2]);
      expect(Math.hypot(...die.centre)).toBeLessThan(1e-4);
    }
  });

  it('opens only housings and the SoC lid, and gives every part its CAD node', () => {
    const kinds = Object.values(hardware).flatMap((d) => allParts(d.parts));
    expect(kinds.filter((p) => p.kind === 'soc').map((p) => p.id)).toEqual(['pi5.soc', 'pi5.soc']);
    expect(hardware['room-node'].parts.filter((p) => p.kind === 'housing').map((p) => p.id)).toContain('enclosure');
    for (const p of kinds) expect(p.cad.node).toBe(p.id);
  });
});

describe('where the devices are installed', () => {
  it('mounts the room node at the camera corner under the ceiling, the radar over the bed', () => {
    expect(node).toEqual([cam.mount[0], cam.mount[1], recording.layout.ceilingHeightM]);
    const r = recording.sensors.find((s) => s.id === 'ceiling-radar');
    expect(installs['ceiling-radar'].position.slice(0, 2)).toEqual(r?.mount.slice(0, 2));
    // The camera sits inside the enclosure's depth.
    const top = partTop(chainTo(hardware['room-node'], 'camera'));
    expect(top.z).toBeLessThan(0);
  });

  it('points the CAD camera where the recorded camera looks', () => {
    const c = assembly.devices.find((d) => d.id === 'room-node')?.parts.find((p) => p.id === 'camera');
    if (!c) throw new Error('no camera');
    const axis = new Vector3(0, 0, 1).applyEuler(new Euler(c.rpyRad[0], c.rpyRad[1], c.rpyRad[2], 'ZYX'));
    expect(axis.dot(new Vector3(...cam.axis).normalize())).toBeGreaterThan(Math.cos((0.5 * Math.PI) / 180));
  });

  it('puts the E-Call receiver in the room node where the radio field has its antenna', () => {
    // The field's receivers are the antenna feeds (A1 pad 1, 34.1 mm from the board centre toward
    // the antenna end, room.rs); the CAD's receiver is the room node's LaunchPad.
    const rxPart = assembly.devices.find((d) => d.id === 'room-node')?.parts.find((p) => p.id === 'receiver');
    if (!rxPart) throw new Error('no receiver');
    const down = new Vector3(0, 0, -0.0341).applyEuler(new Euler(...rxPart.rpyRad, 'ZYX'));
    const feed = new Vector3(...node).add(new Vector3(...rxPart.posM)).add(down);
    const nearest = Math.min(...receivers.map((r) => feed.distanceTo(new Vector3(...r.positionM))));
    expect(nearest).toBeLessThan(0.01);
  });

  it('slides the robot bay out toward the camera when opened', () => {
    const i = robotInstall([1, 2], 0.3);
    expect(liftedOut(i, 0, 0).position).toEqual(i.position);
    const out = liftedOut(i, Math.PI / 2, 1).position;
    expect(out[0]).toBeCloseTo(1, 9);
    expect(out[1]).toBeGreaterThan(2);
    expect(out[2]).toBeGreaterThan(0);
  });
});

describe('the stage levels', () => {
  it('goes apartment → device → board → chip', () => {
    expect(focusTrail('room-node/soc')).toEqual(['apartment', 'room-node', 'room-node/board', 'room-node/soc']);
    expect(within('room-node/soc', 'room-node')).toBe(true);
    expect(within('robot/board', 'room-node')).toBe(false);
    for (const id of FOCUS_IDS) if (id !== 'apartment') expect(FOCUS[id].parent).not.toBeNull();
  });

  it('looks at a board on a wall face-on and at a flat one from the stage diagonal', () => {
    expect(facingAzimuth([0, 0, 1], 0.7)).toBe(0.7);
    expect(facingAzimuth(null, 0.7)).toBe(0.7);
    expect(facingAzimuth([-1, 0, 0], 0.7)).toBeCloseTo(Math.PI, 12);
    // Never behind a wall: a board whose face looks out of the apartment keeps the fallback.
    expect(facingAzimuth([-1, 0, 0], 0.7, () => false)).toBe(0.7);
    // The room node's Pi stands on the east wall: face-on when its components look into the room.
    const n = focusNormal('room-node/board', hardware, installs);
    const pts = focusPoints('room-node/board', hardware, installs, null) ?? [];
    if (!n) throw new Error('no normal');
    expect(Math.abs(n[2])).toBeLessThan(0.1);
    const inside = inFront(pts, recording.layout.rooms, n);
    const az = facingAzimuth(n, 0.7, (d) => inFront(pts, recording.layout.rooms, d));
    expect(az).toBeCloseTo(inside ? Math.atan2(n[1], n[0]) : 0.7, 12);
    // A point 0.3 m in from the board, on the side away from its face, is in the bedroom.
    expect(inFront(pts, recording.layout.rooms, [-n[0], -n[1], 0]) || inside).toBe(true);
  });

  it('frames the chip inside the board inside the device', () => {
    const at = (id: Parameters<typeof focusPoints>[0]) => focusPoints(id, hardware, installs, null) ?? [];
    const span = (pts: number[][]) => Math.max(...pts.map((p) => p[0] as number)) - Math.min(...pts.map((p) => p[0] as number));
    const soc = at('room-node/soc');
    const board = at('room-node/board');
    const device = at('room-node');
    expect(soc).toHaveLength(8);
    expect(span(soc)).toBeLessThan(span(board));
    expect(span(board)).toBeLessThan(span(device));
    expect(focusPoints('apartment', hardware, installs, null)).toBeNull();
  });
});

describe('the SoC floorplan', () => {
  const procs = model.processes.filter((p) => p.computer === 'room-node');
  const w = 0.0107;
  const layout = socLayout(w, w, PI5_CORES, procs);

  it('has one tile per core inside the die', () => {
    const tiles = coreTiles(w, w, PI5_CORES);
    expect(tiles).toHaveLength(4);
    for (const t of tiles) {
      expect(Math.abs(t.at[0]) + t.size[0] / 2).toBeLessThan(w / 2);
      expect(Math.abs(t.at[1]) + t.size[1] / 2).toBeLessThan(w / 2);
    }
  });

  it('sizes blocks by measured memory and CPU, and puts each on its cores', () => {
    const block = (id: string) => layout.blocks.find((b) => b.process.id === id);
    const tile = (i: number) => layout.cores[i];
    const care = block('care-node');
    const t2 = tile(2);
    expect(care && t2 && Math.abs(care.at[0] - t2.at[0]) < t2.size[0] / 2).toBe(true);
    expect(care && t2 && Math.abs(care.at[1] - t2.at[1]) < t2.size[1] / 2).toBe(true);
    const ceil = block('ceiling-node');
    const memoryK = ceil?.process.memoryK;
    if (!ceil || !memoryK) throw new Error('ceiling-node has no measured memory');
    // Two measured processes on the same CPUs: the footprint's side goes as the square root of memory.
    const quarter = { ...ceil.process, id: 'quarter', memoryK: memoryK / 4 };
    const pair = socLayout(w, w, PI5_CORES, [ceil.process, quarter], memoryK).blocks;
    expect((pair[1]?.side ?? 0) / (pair[0]?.side ?? 1)).toBeCloseTo(0.5, 9);
    // A process of the QNX HIL run that no supervisor plan starts is unpinned and says what started
    // it: the gateway (out of the room node's plan since 20b24b47, SECURITY.md) and the robot's.
    const gw = block('gateway');
    expect(gw?.process.cpus).toBeNull();
    expect(gw?.process.source).toBe('started by the QNX HIL image');
    const robotNode = model.processes.find((p) => p.id === 'robot-node');
    expect(robotNode?.cpus).toBeNull();
    expect(robotNode?.source).toBe('started by the QNX HIL image');
    expect(ceil.height > 0).toBe(true);
    expect(block('vigil-ecall')?.height).toBe(0);
  });
});

describe('panel charts', () => {
  it('bins every recorded call into shares that sum to 100 %', () => {
    const link = evidence.calls.links[0];
    if (!link) throw new Error('no recorded links');
    const range = decadeRange(link.roundTripUs);
    const h = logHistogram(link.roundTripUs, range);
    expect(h.reduce((s, p) => s + p.y, 0)).toBeCloseTo(100, 6);
    expect(10 ** range[0]).toBeLessThanOrEqual(Math.min(...link.roundTripUs));
    expect(10 ** range[1]).toBeGreaterThanOrEqual(Math.max(...link.roundTripUs));
  });

  it('pairs the Linux and QNX events of the open loop as compare.json counted them', () => {
    const pairs = eventPairs(evidence.events.linux.events, evidence.events.qnx.events);
    const matched = pairs.filter((p) => p.dtS !== null);
    // The published run: every event identical on both OSes (summary.openLoop).
    expect(matched).toHaveLength(evidence.summary.openLoop.eventsIdentical);
    expect(pairs.length - matched.length).toBe(evidence.summary.openLoop.eventsUnmatched);
    for (const p of matched) expect(Math.abs(p.dtS ?? 1)).toBeLessThan(1e-9);
    // An event only one OS raised stays unmatched.
    const extra = { t: 1, kind: 'Fall', severity: 'Critical', source: 'x', message: 'm' };
    const odd = eventPairs([extra], []);
    expect(odd).toEqual([{ linux: 0, qnx: null, dtS: null }]);
  });

  it("draws the event lanes over their own run's length, every event on the axis", () => {
    const px = 240;
    const axis = laneAxis(evidence.events, px, 6, () => 30);
    // events.json's durationS: the replayed recording's 420 s, not the Twin's night (1080 s).
    expect(axis.durationS).toBe(evidence.events.durationS);
    expect(axis.durationS).not.toBe(recording.meta.durationS);
    expect(axis.at(0)).toBe(0);
    expect(axis.at(axis.durationS)).toBe(px);
    expect(axis.ticks[0]).toBe(0);
    expect(axis.ticks.at(-1)).toBeLessThanOrEqual(axis.durationS);
    for (const lane of [evidence.events.linux, evidence.events.qnx]) {
      for (const e of lane.events) {
        expect(axis.at(e.t)).toBeGreaterThanOrEqual(0);
        expect(axis.at(e.t)).toBeLessThanOrEqual(px);
      }
    }
    // The run's 22 events end at 211.2 s: on its own axis, about half of it.
    const last = Math.max(...evidence.events.qnx.events.map((e) => e.t));
    expect(axis.at(last) / px).toBeGreaterThan(0.45);
  });

  it('plots the message-passing bench by payload, per node', () => {
    const lines = benchLines(evidence.summary.messagePassing);
    expect(lines).toHaveLength(new Set(evidence.summary.messagePassing.map((b) => b.node)).size);
    for (const l of lines) expect(l.points.map((p) => 2 ** p.x)).toEqual([16, 1024, 16384]);
  });
});

describe('flow routes', () => {
  it('runs a cable along the ceiling and gives every leg the same share of the trip', () => {
    const out: Vector3[] = [];
    const n = legRoute('cable', new Vector3(0, 2.38, 0), new Vector3(3, 2.36, -2), 2.4, out);
    expect(out[1]?.y).toBeCloseTo(2.4 - CABLE_DROP_M, 9);
    expect(polylineLength(out, n)).toBeGreaterThan(5);
    const p = alongPolyline(out, n, 1, new Vector3());
    expect(p.distanceTo(new Vector3(3, 2.36, -2))).toBeLessThan(1e-9);
    expect(legAt(0.5, 4)).toEqual({ leg: 2, t: 0 });
    expect(legAt(1, 3).leg).toBe(2);
  });
});
