import { describe, expect, it } from 'vitest';
import type { Recording } from '@/data/contract';
import { RecordingError } from '@/data/feeds/recordingErrors';
import { parseCeilingRadar, pointDistanceM, rangePoints } from '@/data/radar/ceilingRadar';
import { jsonAsset } from '@/test/fixtures';
import hilInputUrl from '../../../../fixtures/recordings/hil/night_bed_exit.json.gz?inline';
import radarText from '../../../public/radar/ceiling_radar.json?raw';
import callsText from '../../../public/qnx/calls.json?raw';
import linuxIpcText from '../../../public/qnx/closed_loop_linux_ipc_report.json?raw';
import processesText from '../../../public/qnx/processes.json?raw';
import summaryText from '../../../public/qnx/summary.json?raw';
import {
  crossOsChecks,
  inFlight,
  QEMU_TIMING_NOTE,
  linkRows,
  observedRequests,
  processRows,
  productProcesses,
  rateKind,
  roundTripLevel,
  slotsFor,
  type InFlight,
} from './qnxDerive';
import eventsText from '../../../public/qnx/events.json?raw';
import {
  parseCalls,
  parseClosedLoop,
  parseEvents,
  parseProcesses,
  parseSummary,
  type QnxEvidence,
} from './qnxEvidence';

const evidence: QnxEvidence = {
  summary: parseSummary(JSON.parse(summaryText)),
  linuxIpc: parseClosedLoop(JSON.parse(linuxIpcText)),
  processes: parseProcesses(JSON.parse(processesText)),
  calls: parseCalls(JSON.parse(callsText)),
  events: parseEvents(JSON.parse(eventsText)),
};

describe('QNX evidence (the published run)', () => {
  it('reads the open loop and the closed loops as recorded', () => {
    const o = evidence.summary.openLoop;
    expect(o.radarIdentical).toBe(36);
    expect(o.radarEstimates).toBe(36);
    expect(o.eventsIdentical).toBe(22);
    expect(o.eventsUnmatched).toBe(0);
    expect(evidence.linuxIpc.nodesOs).toBe('linux x86_64');
    expect(evidence.linuxIpc.pass).toBe(true);
  });

  it('turns them into the cross-OS checks, never claiming an unmeasured result', () => {
    const checks = crossOsChecks(evidence);
    const ids = ['open-loop', 'closed-loop-linux-ipc'];
    expect(checks.map((c) => c.id)).toEqual(
      evidence.summary.closedLoop === null ? ids : [...ids, 'closed-loop-qnx'],
    );
    expect(checks[0]?.status).toBe('identical');
    expect(checks[0]?.facts[0]?.value).toBe('36/36 estimates identical');
    expect(checks[0]?.facts[1]?.value).toBe('22/22 identical');
    expect(checks[0]?.compares).toMatch(/^true states replayed/);
    expect(checks[1]?.status).toBe('identical');
    expect(checks[1]?.compares).toMatch(/^the first 190 s of the whole world/);
    for (const c of checks) expect(c.facts.length, c.id).toBeGreaterThan(0);
  });

  it('shows no closed loop on QNX when the evidence has no result for it', () => {
    const without = { ...evidence, summary: { ...evidence.summary, closedLoop: null } };
    expect(crossOsChecks(without).map((c) => c.id)).toEqual(['open-loop', 'closed-loop-linux-ipc']);
  });

  it('marks a closed loop with any difference as differing', () => {
    const differs = {
      ...evidence,
      linuxIpc: { ...evidence.linuxIpc, robotMaxPositionDiffM: 0.01 },
    };
    expect(crossOsChecks(differs)[1]?.status).toBe('differs');
  });

  it('has one row per QNX process with its measured CPU and memory', () => {
    const rows = processRows(evidence);
    expect(rows.map((r) => r.binary).sort()).toEqual([
      'care-node',
      'ceiling-node',
      'gateway',
      'robot-node',
    ]);
    const ceiling = rows.find((r) => r.binary === 'ceiling-node');
    expect(ceiling?.name).toBe('vigil-ceiling-1');
    expect(ceiling?.handler?.p50Us).toBe(evidence.summary.qnx.timing.radar_node?.p50Us);
    expect(ceiling?.cpuSamples).toBe(evidence.processes.hogs.samples);
    const gateway = rows.find((r) => r.binary === 'gateway');
    expect(gateway?.name).toBe('gateway');
    expect(gateway?.handler).toBeNull();
    for (const r of rows) {
      expect(r.memoryPeakK).toBeGreaterThan(0);
      expect(r.codeK).toBeGreaterThan(0);
    }
  });

  it('gives every timed link its request types, rate and round trip', () => {
    const rows = linkRows(evidence);
    expect(rows.map((r) => r.timed.request)).toEqual([
      'CeilingReq::Radar',
      'CareReq::Observe',
      'RobotReq::Tick',
    ]);
    for (const r of rows) {
      expect(r.requests).toContain(r.timed.request.split('::')[1]);
      expect(r.timed.roundTripUs.length).toBe(r.roundTrip.n);
      // The published per-call round trips are the ones the summary's p50 was taken from.
      const below = r.timed.roundTripUs.filter((us) => us <= r.roundTrip.p50Us + 0.05).length;
      expect(below / r.timed.count).toBeGreaterThan(0.49);
      expect(below / r.timed.count).toBeLessThan(0.51);
    }
    expect(rows[1]?.timed.ratePerS).toBeCloseTo(10);
  });

  it('says a product process ran on QNX only when the recorded run carried its request', async () => {
    // The devices of the night the HIL replayed (its pinned input), not the site's current night.
    const recording = await jsonAsset<Recording>(hilInputUrl);
    const all = productProcesses(evidence, recording.devices);
    const observed = observedRequests(evidence);
    const running = all
      .filter((p) => p.runsIn)
      .map((p) => `${p.deviceId}:${p.name}→${p.runsIn?.binary}`);
    expect(running).toEqual([
      'ceiling-node-1:vigil-radar→ceiling-node',
      'ceiling-node-1:vigil-care→care-node',
      'ceiling-node-1:vigil-ipc→gateway',
      'robot:vigil-robot→robot-node',
      'robot:vigil-nav→robot-node',
      'robot:vigil-ipc→gateway',
    ]);
    for (const p of all) if (p.runsIn && p.request) expect(observed.has(p.request)).toBe(true);
    // Built for QNX (ceiling-node serves CeilingReq::Camera, robot-node RobotReq::Radar), but the
    // recorded run made no such call: built, not run on QNX.
    const builtOnly = all
      .filter((p) => p.builtIn && !p.runsIn)
      .map((p) => `${p.deviceId}:${p.name}→${p.request}`);
    expect(builtOnly).toEqual([
      'ceiling-node-1:vigil-perception→CeilingReq::Camera',
      'robot:vigil-radar→RobotReq::Radar',
    ]);
    expect(rateKind(evidence)).toBe('scheduled');
    const planned = all.filter((p) => p.planned).map((p) => p.name);
    expect(planned).toEqual([
      'vigil-camd',
      'vigil-perception',
      'vigil-privacy',
      'vigil-uplink',
      'vigil-supervisor',
      'vigil-lidard',
      'vigil-motord',
      'vigil-safety',
      'vigil-audio',
    ]);
    // vigil-perception is built (CPU, ceiling-node) but did not run on QNX; its NPU part is planned.
    const perception = all.find((p) => p.name === 'vigil-perception');
    expect(perception?.builtIn?.binary).toBe('ceiling-node');
    expect(perception?.runsIn).toBeNull();
    expect(perception?.planned).toMatch(/TIDL|Hailo/);
  });

  it('rejects files that lack what the page needs', () => {
    const summary = JSON.parse(summaryText) as Record<string, unknown>;
    delete summary.openLoop;
    expect(() => parseSummary(summary)).toThrow(RecordingError);
    const calls = JSON.parse(callsText) as { links: { count: number }[] };
    (calls.links[0] as { count: number }).count += 1;
    expect(() => parseCalls(calls)).toThrow(/count/);
    const events = JSON.parse(eventsText) as Record<string, unknown>;
    expect(() => parseEvents({ ...events, durationS: undefined })).toThrow(/durationS/);
    expect(() => parseEvents({ ...events, durationS: 0 })).toThrow(/not a length/);
    // Shorter than the run's last event (211.2 s): an event outside the span is refused.
    expect(() => parseEvents({ ...events, durationS: 200 })).toThrow(/outside the 200 s run/);
  });

  it("spans the events over the recording the open loops replayed, not the Twin's night", async () => {
    // The pinned input of the QNX run (inputs.sha256), as sync.py checked it (#266).
    const input = await jsonAsset<Recording>(hilInputUrl);
    expect(evidence.events.durationS).toBe(input.meta.durationS);
    expect(evidence.events.durationS).toBe(420);
    for (const lane of [evidence.events.linux, evidence.events.qnx]) {
      for (const e of lane.events) {
        expect(e.t).toBeGreaterThanOrEqual(0);
        expect(e.t).toBeLessThanOrEqual(evidence.events.durationS);
      }
    }
  });
});

describe('messages in flight', () => {
  it('sends calls at the measured rate, in recorded order, each for the travel time', () => {
    const out: InFlight = { call: -1, progress: -1 };
    // 10 calls/s, 1 s on screen: at t = 2.05 the newest call (k = 20) has just left.
    expect(inFlight(10, 4200, 1, 2.05, 0, out)).toBe(true);
    expect(out.call).toBe(20);
    expect(out.progress).toBeCloseTo(0.05);
    expect(inFlight(10, 4200, 1, 2.05, 9, out)).toBe(true);
    expect(out.call).toBe(11);
    expect(out.progress).toBeCloseTo(0.95);
    // Ten emissions ago is past the travel time: the slot is empty.
    expect(inFlight(10, 4200, 1, 2.05, 10, out)).toBe(false);
    // Before the first call.
    expect(inFlight(10, 4200, 1, 0.05, 1, out)).toBe(false);
    // The record loops: call k = 4205 is recorded call 5.
    expect(inFlight(10, 4200, 1, 420.5, 0, out)).toBe(true);
    expect(out.call).toBe(5);
    expect(slotsFor(10, 1)).toBe(11);
  });

  it('colours a round trip on a log scale from 100 µs to 10 ms', () => {
    expect(roundTripLevel(50)).toBe(0);
    expect(roundTripLevel(100)).toBe(0);
    expect(roundTripLevel(1000)).toBeCloseTo(0.5);
    expect(roundTripLevel(10_000)).toBe(1);
    expect(roundTripLevel(1e7)).toBe(1);
  });
});

describe('ceiling radar configuration', () => {
  const radar = parseCeilingRadar(JSON.parse(radarText));

  it('is the 60.5 GHz A121 with a 4.96 mm wavelength', () => {
    expect(radar.carrierHz).toBe(60.5e9);
    expect(radar.wavelengthM * 1000).toBeCloseTo(4.955, 3);
    expect(radar.device).toBe('ceiling-node-1');
  });

  it('measures the configured range points', () => {
    const points = rangePoints(radar);
    expect(points.length).toBe(radar.numPoints);
    expect(points[0]).toBeCloseTo(radar.rangeM[0]);
    expect(pointDistanceM(radar, 1) - pointDistanceM(radar, 0)).toBeCloseTo(
      radar.stepLength * radar.pointSpacingM,
    );
    expect(points[points.length - 1]).toBeLessThanOrEqual(radar.rangeM[1] + 1e-9);
  });

  it('rejects an inconsistent wavelength', () => {
    const bad = { ...(JSON.parse(radarText) as Record<string, unknown>), wavelengthM: 0.005 };
    expect(() => parseCeilingRadar(bad)).toThrow(/wavelength/);
  });
});

describe('the QNX timing note', () => {
  it('names where every QNX timing ran, and nothing else', () => {
    expect(QEMU_TIMING_NOTE).toBe('QEMU TCG (emulated)');
  });
});
