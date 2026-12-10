/**
 * The hardware's 3D assembly (web/public/hardware/assembly.json, written by
 * vigil_robot_files --web-out with robot.json, in the same manifest): every
 * part placed where the design puts it, every cable routed with its bus and
 * rated rate or current, every sensor's field of view. hardwareStore loads
 * and verifies it; this module parses it and does its geometry.
 */
import type {
  AsmBody,
  AsmCable,
  AsmField,
  AsmPart,
  AsmWaypoint,
  AssemblyExport,
  DeviceAssembly,
  SensorKind,
} from '@/data/contract';

export const ASSEMBLY_SCHEMA = 'vigil-assembly/1';

export class AssemblyError extends Error {}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null;
}

/** Validate the shape the scene relies on; throws on anything unexpected. */
export function parseAssembly(data: unknown): AssemblyExport {
  if (!isRecord(data) || data.schema !== ASSEMBLY_SCHEMA) {
    throw new AssemblyError(`assembly.json: expected schema ${ASSEMBLY_SCHEMA}`);
  }
  if (!Array.isArray(data.devices) || !Array.isArray(data.findings)) {
    throw new AssemblyError('assembly.json: devices and findings must be arrays');
  }
  for (const d of data.devices as unknown[]) {
    if (!isRecord(d) || typeof d.id !== 'string')
      throw new AssemblyError('assembly.json: device without id');
    for (const key of ['bodies', 'parts', 'cables', 'clips', 'grommets', 'fields']) {
      if (!Array.isArray(d[key]))
        throw new AssemblyError(`assembly.json: device ${d.id} has no ${key}`);
    }
    for (const c of d.cables as unknown[]) {
      if (!isRecord(c) || !Array.isArray(c.route) || c.route.length < 2) {
        throw new AssemblyError(`assembly.json: device ${d.id} has a cable without a route`);
      }
    }
  }
  return data as unknown as AssemblyExport;
}

export function deviceById(a: AssemblyExport, id: string): DeviceAssembly {
  const d = a.devices.find((x) => x.id === id);
  if (!d) throw new AssemblyError(`assembly.json has no device ${id}`);
  return d;
}

/** Each kind of sensor fixed in a room: its device and field in the assembly, and its name in words. */
const FIXED_SENSORS: Partial<Record<SensorKind, { device: string; field: string; words: string }>> =
  {
    CeilingCamera: { device: 'room-node', field: 'camera_fov', words: 'ceiling camera' },
    Radar60GHz: { device: 'ceiling-radar', field: 'radar_beam', words: 'ceiling radar' },
  };

/**
 * The field of view and range of a sensor fixed in a room, by its kind
 * (`RegisteredSensor.kind`), as vigil-hw designs it. Null for the robot's own
 * sensors, which move with it.
 */
export function fixedSensorField(a: AssemblyExport, kind: SensorKind): AsmField | null {
  const at = FIXED_SENSORS[kind];
  if (!at) return null;
  const f = deviceById(a, at.device).fields.find((x) => x.id === at.field);
  if (!f) throw new AssemblyError(`assembly.json: ${at.device} has no field ${at.field}`);
  return f;
}

/** A sensor fixed in a room, in words ("ceiling camera"); null for the robot's own. */
export function fixedSensorWords(kind: SensorKind): string | null {
  return FIXED_SENSORS[kind]?.words ?? null;
}

// ----- geometry (device frame: the robot frame, z up) ------------------------

export type V3 = [number, number, number];

/** A body's origin at neck extension `neckM`: it rises by its share of the stroke (neckTravel). */
export function bodyOrigin(device: DeviceAssembly, bodyId: string, neckM: number): V3 {
  const b: AsmBody | undefined = device.bodies.find((x) => x.id === bodyId);
  if (!b) return [0, 0, 0];
  const lift = b.neckTravel * (neckM - device.neckM);
  return [b.originM[0], b.originM[1], b.originM[2] + lift];
}

/** Share of the neck's stroke a body rides (0 for the base, 1 for the head). */
export function bodyTravel(device: DeviceAssembly, bodyId: string): number {
  return device.bodies.find((b) => b.id === bodyId)?.neckTravel ?? 0;
}

/**
 * Explode offset of a part for a factor k in [0, 1]: base parts spread
 * outward from the axis and the electronics lift above the shell; parts that
 * ride the neck (the head, the telescope sections) rise with the head's lift
 * (`headLift`) by their share of the stroke, so the telescope draws out evenly.
 */
export function explodeOffset(
  device: DeviceAssembly,
  part: AsmPart,
  k: number,
  headLift: number,
): V3 {
  if (k <= 0) return [0, 0, 0];
  const travel = bodyTravel(device, part.body);
  if (travel > 0) return [0, 0, headLift * travel];
  const [x, y, z] = part.posM;
  const r = Math.hypot(x, y);
  const out = 0.18 * k;
  const ux = r > 1e-6 ? x / r : 0;
  const uy = r > 1e-6 ? y / r : 0;
  // Higher parts lift more, so the levels separate.
  const lift = (0.12 + 1.1 * z) * k;
  return [ux * out, uy * out, lift];
}

/** Device-frame point of a waypoint. */
export function waypointPoint(
  device: DeviceAssembly,
  w: AsmWaypoint,
  neckM: number,
  out: V3 = [0, 0, 0],
): V3 {
  const o = bodyOrigin(device, w.body, neckM);
  out[0] = o[0] + w.posM[0];
  out[1] = o[1] + w.posM[1];
  out[2] = o[2] + w.posM[2];
  return out;
}

/** How far along a cable from each end the explode carries it with its part (m) [D]. */
export const EXPLODE_LEAD_M = 0.08;

/**
 * Write a cable's route into `dst` (xyz triples) at neck `neckM`. Exploded,
 * each end follows its part (`fromOffset`, `toOffset`) and the pull fades
 * out over the first EXPLODE_LEAD_M of the cable, while the harness stays
 * where it is clipped: points on the base keep their place and points on the
 * neck and head rise with the head (`headLift`). Returns the point count.
 */
export function writeRoute(
  device: DeviceAssembly,
  cable: AsmCable,
  neckM: number,
  fromOffset: V3,
  toOffset: V3,
  headLift: number,
  dst: Float32Array,
): number {
  const n = Math.min(cable.route.length, Math.floor(dst.length / 3));
  const p: V3 = [0, 0, 0];
  for (let i = 0; i < n; i++) {
    const wpt = cable.route[i];
    if (!wpt) break;
    waypointPoint(device, wpt, neckM, p);
    dst[i * 3] = p[0];
    dst[i * 3 + 1] = p[1];
    dst[i * 3 + 2] = p[2] + headLift * bodyTravel(device, wpt.body);
  }
  // Arc length from each end, on the unexploded route.
  const pull = (offset: V3, from: number, step: number) => {
    if (offset[0] === 0 && offset[1] === 0 && offset[2] === 0) return;
    let s = 0;
    let px = dst[from * 3] ?? 0;
    let py = dst[from * 3 + 1] ?? 0;
    let pz = dst[from * 3 + 2] ?? 0;
    for (let i = from; i >= 0 && i < n; i += step) {
      const x = dst[i * 3] ?? 0;
      const y = dst[i * 3 + 1] ?? 0;
      const z = dst[i * 3 + 2] ?? 0;
      s += Math.hypot(x - px, y - py, z - pz);
      px = x;
      py = y;
      pz = z;
      if (s >= EXPLODE_LEAD_M) break;
      const w = 1 - s / EXPLODE_LEAD_M;
      dst[i * 3] = x + offset[0] * w;
      dst[i * 3 + 1] = y + offset[1] * w;
      dst[i * 3 + 2] = z + offset[2] * w;
    }
  };
  // The head end already rides with the head; only a base part's explode pulls.
  const lifted = (end: number, o: V3): V3 => {
    const w = cable.route[end];
    const rides = w ? bodyTravel(device, w.body) : 0;
    return [o[0], o[1], o[2] - headLift * rides];
  };
  pull(lifted(0, fromOffset), 0, 1);
  pull(lifted(n - 1, toOffset), n - 1, -1);
  return n;
}

/** Cumulative lengths of a polyline of `n` points; returns the total. */
export function cumulativeLengths(points: Float32Array, n: number, dst: Float32Array): number {
  dst[0] = 0;
  for (let i = 1; i < n; i++) {
    const dx = (points[i * 3] ?? 0) - (points[(i - 1) * 3] ?? 0);
    const dy = (points[i * 3 + 1] ?? 0) - (points[(i - 1) * 3 + 1] ?? 0);
    const dz = (points[i * 3 + 2] ?? 0) - (points[(i - 1) * 3 + 2] ?? 0);
    dst[i] = (dst[i - 1] ?? 0) + Math.hypot(dx, dy, dz);
  }
  return dst[n - 1] ?? 0;
}

/** Point at arc length s along the polyline (cumulative lengths `cum`). */
export function pointAt(
  points: Float32Array,
  cum: Float32Array,
  n: number,
  s: number,
  out: V3,
): V3 {
  let i = 1;
  while (i < n - 1 && (cum[i] ?? 0) < s) i++;
  const s0 = cum[i - 1] ?? 0;
  const s1 = cum[i] ?? 0;
  const t = s1 > s0 ? Math.min(1, Math.max(0, (s - s0) / (s1 - s0))) : 0;
  for (let k = 0; k < 3; k++) {
    const a = points[(i - 1) * 3 + k] ?? 0;
    const b = points[i * 3 + k] ?? 0;
    out[k] = a + (b - a) * t;
  }
  return out;
}

/**
 * How a bus is animated: particle speed (m/s along the cable) and count,
 * monotonic in the bus's rated rate on a log scale, so a 5 Gbit/s USB 3
 * link visibly outruns a 460.8 kbaud UART. Buses whose rate the design does
 * not specify flow slowly and dimly (`known: false`).
 */
export function flowFor(rateBps: number | null | undefined): {
  speed: number;
  count: number;
  known: boolean;
} {
  if (typeof rateBps !== 'number' || !(rateBps > 0)) return { speed: 0.04, count: 2, known: false };
  const decades = Math.log10(rateBps); // 5.7 (UART) … 9.9 (PCIe)
  const t = Math.min(1, Math.max(0, (decades - 5) / 5));
  return { speed: 0.06 + 0.5 * t, count: Math.round(3 + 9 * t), known: true };
}

/** Power pulses: speed and size grow with the carried current. */
export function powerFlowFor(currentA: number | null | undefined): {
  speed: number;
  size: number;
  known: boolean;
} {
  if (typeof currentA !== 'number' || !(currentA > 0))
    return { speed: 0.05, size: 0.004, known: false };
  const t = Math.min(1, Math.sqrt(currentA / 4));
  return { speed: 0.05 + 0.25 * t, size: 0.004 + 0.006 * t, known: true };
}

export function formatRate(bps: number): string {
  if (bps >= 1e9) return `${(bps / 1e9).toFixed(bps % 1e9 === 0 ? 0 : 1)} Gbit/s`;
  if (bps >= 1e6) return `${(bps / 1e6).toFixed(bps % 1e6 === 0 ? 0 : 1)} Mbit/s`;
  if (bps >= 1e3) return `${(bps / 1e3).toFixed(1)} kbit/s`;
  return `${bps} bit/s`;
}

/**
 * What a cable carries, in a few words: a data link's rated rate; a supply's current
 * (and voltage) where the power budget gives it; otherwise what the line is, from its
 * datasheets (vigil-hw: "24 V STO, 2 ch, ≤ 10 ms", "3.3 V logic", "15.0-25.2 V pack").
 */
export function lineLabel(c: AsmCable): string {
  if (typeof c.rateBps === 'number') return formatRate(c.rateBps);
  if (c.kind === 'Power' && typeof c.currentA === 'number') {
    const v = typeof c.voltageV === 'number' ? ` at ${Number(c.voltageV.toFixed(1))} V` : '';
    return `${c.currentA.toFixed(2)} A${v}`;
  }
  if (c.signal) return c.signal.summary;
  throw new AssemblyError(`cable ${c.id} (${c.bus}) has neither a rate nor a description`);
}

/** Where lineLabel's words come from, for a tooltip. */
export function lineTitle(c: AsmCable): string {
  if (typeof c.rateBps === 'number' && c.rateSource) return c.rateSource;
  if (c.kind === 'Power' && typeof c.currentA === 'number' && c.currentSource)
    return c.currentSource;
  if (c.signal) return `${c.signal.detail} (${c.signal.source})`;
  return c.source;
}
