import { describe, expect, it } from 'vitest';
import {
  bodyOrigin,
  bodyTravel,
  cumulativeLengths,
  EXPLODE_LEAD_M,
  deviceById,
  explodeOffset,
  fixedSensorField,
  fixedSensorWords,
  flowFor,
  formatRate,
  lineLabel,
  lineTitle,
  parseAssembly,
  pointAt,
  powerFlowFor,
  writeRoute,
  type V3,
} from './assembly';
import assemblyText from '../../../public/hardware/assembly.json?raw';

const published = parseAssembly(JSON.parse(assemblyText));

describe('the published assembly', () => {
  it('gives the fields of the sensors fixed in a room, and none to the robot’s own', () => {
    const camera = fixedSensorField(published, 'CeilingCamera');
    expect([camera?.kind, camera?.hFovDeg, camera?.vFovDeg, camera?.rangeM]).toEqual([
      'Frustum',
      102,
      67,
      3,
    ]);
    const radar = fixedSensorField(published, 'Radar60GHz');
    expect(radar?.kind).toBe('Cone');
    expect(radar?.hFovDeg).toBeGreaterThan(0);
    expect(fixedSensorField(published, 'DepthCamera')).toBeNull();
    expect([fixedSensorWords('CeilingCamera'), fixedSensorWords('Lidar')]).toEqual([
      'ceiling camera',
      null,
    ]);
  });

  it('has the robot, the room node, the ceiling radar and the pendant', () => {
    // The walker hitch kit went with the walker-delivery descope (2026-11-15): vigil-hw no longer
    // exports it and the page does not offer it. An export written before then still lists it
    // last; nothing here needs it.
    const ids = published.devices.map((d) => d.id).filter((id) => id !== 'walker-kit');
    expect(ids).toEqual(['robot', 'room-node', 'ceiling-radar', 'pendant']);
  });

  it('routes every robot cable from its part to its part', () => {
    const robot = deviceById(published, 'robot');
    const ids = new Set(robot.parts.map((p) => p.id));
    for (const c of robot.cables) {
      expect(ids.has(c.from.part), `${c.id} from ${c.from.part}`).toBe(true);
      expect(ids.has(c.to.part), `${c.id} to ${c.to.part}`).toBe(true);
      const buf = new Float32Array(c.route.length * 3);
      const n = writeRoute(robot, c, robot.neckM, [0, 0, 0], [0, 0, 0], 0, buf);
      const cum = new Float32Array(n);
      const len = cumulativeLengths(buf, n, cum);
      // At the published neck the drawn length is the exported length.
      expect(len).toBeCloseTo(c.lengthM, 4);
    }
  });

  it('moves head cables with the neck and leaves base cables alone', () => {
    const robot = deviceById(published, 'robot');
    const head = bodyOrigin(robot, 'head', robot.neckM + 0.1);
    expect(head[2] - bodyOrigin(robot, 'head', robot.neckM)[2]).toBeCloseTo(0.1, 9);
    expect(bodyOrigin(robot, 'base', robot.neckM + 0.1)).toEqual([0, 0, 0]);
  });

  it('cites a source for every dimension it draws', () => {
    for (const d of published.devices) {
      for (const p of d.parts) {
        for (const dim of p.dims)
          expect(dim.source.length, `${p.id} ${dim.quantity}`).toBeGreaterThan(0);
      }
    }
  });
});

describe('flows', () => {
  it('runs faster buses faster', () => {
    const uart = flowFor(460_800);
    const usb3 = flowFor(5e9);
    expect(usb3.speed).toBeGreaterThan(uart.speed);
    expect(usb3.count).toBeGreaterThan(uart.count);
    expect(flowFor(null).known).toBe(false);
  });

  it('grows power pulses with current', () => {
    expect(powerFlowFor(2.7).size).toBeGreaterThan(powerFlowFor(0.23).size);
    expect(powerFlowFor(undefined).known).toBe(false);
  });

  it('says what every published line carries, never a placeholder', () => {
    for (const d of published.devices) {
      for (const c of d.cables) {
        const label = lineLabel(c);
        expect(label.length, `${d.id}/${c.id}`).toBeGreaterThan(2);
        expect(label).not.toMatch(/not specified|unknown|^power$|^—$/);
        expect(lineTitle(c).length).toBeGreaterThan(5);
      }
    }
  });

  it('formats rates', () => {
    expect(formatRate(5e9)).toBe('5 Gbit/s');
    expect(formatRate(460_800)).toBe('460.8 kbit/s');
  });
});

describe('geometry', () => {
  it('walks a polyline by arc length', () => {
    const pts = new Float32Array([0, 0, 0, 1, 0, 0, 1, 2, 0]);
    const cum = new Float32Array(3);
    expect(cumulativeLengths(pts, 3, cum)).toBeCloseTo(3);
    const out: V3 = [0, 0, 0];
    expect(pointAt(pts, cum, 3, 2, out)).toEqual([1, 1, 0]);
  });

  it('keeps assembled parts in place and spreads exploded ones', () => {
    const robot = deviceById(published, 'robot');
    const lidar = robot.parts.find((p) => p.id === 'lidar');
    if (!lidar) throw new Error('no lidar');
    expect(explodeOffset(robot, lidar, 0, 0)).toEqual([0, 0, 0]);
    expect(explodeOffset(robot, lidar, 1, 0)[2]).toBeGreaterThan(0);
  });

  it('draws the telescope out evenly: each section rises by its share of the head lift', () => {
    const robot = deviceById(published, 'robot');
    const sections = robot.parts.filter((p) => p.id.startsWith('neck_') && p.id !== 'neck_1');
    expect(sections.length).toBeGreaterThan(0);
    for (const s of sections) {
      const travel = bodyTravel(robot, s.body);
      expect(travel).toBeGreaterThan(0);
      expect(explodeOffset(robot, s, 1, 0.4)).toEqual([0, 0, 0.4 * travel]);
    }
    const head = robot.parts.find((p) => p.id === 'head');
    if (!head) throw new Error('no head');
    expect(explodeOffset(robot, head, 1, 0.4)).toEqual([0, 0, 0.4]);
  });

  it('pulls each end out with its part and leaves the harness where it is clipped', () => {
    const robot = deviceById(published, 'robot');
    // A base-to-base cable long enough to have points past both ends' pull.
    const c = robot.cables.find(
      (x) => x.route.every((w) => w.body === 'base') && x.lengthM > 3 * EXPLODE_LEAD_M,
    );
    if (!c) throw new Error('no long base cable');
    const n = c.route.length;
    const rest = new Float32Array(n * 3);
    const out = new Float32Array(n * 3);
    writeRoute(robot, c, robot.neckM, [0, 0, 0], [0, 0, 0], 0, rest);
    writeRoute(robot, c, robot.neckM, [0.1, 0, 0.2], [0, -0.1, 0.3], 0.5, out);
    expect(out[0]).toBeCloseTo((rest[0] ?? 0) + 0.1, 6);
    expect(out[2]).toBeCloseTo((rest[2] ?? 0) + 0.2, 6);
    expect(out[(n - 1) * 3 + 1]).toBeCloseTo((rest[(n - 1) * 3 + 1] ?? 0) - 0.1, 6);
    expect(out[(n - 1) * 3 + 2]).toBeCloseTo((rest[(n - 1) * 3 + 2] ?? 0) + 0.3, 6);
    // Past EXPLODE_LEAD_M from both ends the cable stays as routed.
    const cum = new Float32Array(n);
    const total = cumulativeLengths(rest, n, cum);
    let checked = 0;
    for (let i = 1; i < n - 1; i++) {
      const s = cum[i] ?? 0;
      if (s <= EXPLODE_LEAD_M || total - s <= EXPLODE_LEAD_M) continue;
      checked++;
      for (let k = 0; k < 3; k++) expect(out[i * 3 + k]).toBeCloseTo(rest[i * 3 + k] ?? 0, 6);
    }
    expect(checked).toBeGreaterThan(0);
  });

  it('carries the neck and head points of a head cable up with the head', () => {
    const robot = deviceById(published, 'robot');
    const c = robot.cables.find((x) => x.route.some((w) => w.body === 'head'));
    if (!c) throw new Error('no head cable');
    const n = c.route.length;
    const rest = new Float32Array(n * 3);
    const out = new Float32Array(n * 3);
    // The ends' offsets as the scene passes them, fully exploded with the head lifted 0.5 m.
    const end = (id: string): V3 => {
      const p = robot.parts.find((x) => x.id === id);
      if (!p) throw new Error(`no part ${id}`);
      return explodeOffset(robot, p, 1, 0.5);
    };
    writeRoute(robot, c, robot.neckM, [0, 0, 0], [0, 0, 0], 0, rest);
    writeRoute(robot, c, robot.neckM, end(c.from.part), end(c.to.part), 0.5, out);
    // Every point on the neck and in the head rises by its body's share of the lift.
    let riding = 0;
    for (let i = 0; i < n; i++) {
      const rides = bodyTravel(robot, c.route[i]?.body ?? '');
      if (rides === 0) continue;
      riding++;
      expect(out[i * 3 + 2]).toBeCloseTo((rest[i * 3 + 2] ?? 0) + 0.5 * rides, 6);
    }
    expect(riding).toBeGreaterThan(1);
  });
});
