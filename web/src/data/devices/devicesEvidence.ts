/**
 * The device results as published by tools/devices/sync_web.py (public/devices/), parsed and
 * validated. Every figure the Devices views show comes from these files, which come from
 * their generators: vigil_ecall_coverage and tools/radio/export_field.py over the full-wave
 * channel of tools/radio/fdtd869.py, vigil_audio_room, and the room node's supervisor plan.
 */
import {
  invalid,
  isObject,
  requireArray,
  requireNumber,
  requireObject,
  type JsonObject,
} from '@/data/feeds/jsonChecks';
import type { Vec2, Vec3 } from '@/lib/vec';

export interface CoverageScenario {
  heightM: number;
  txDbm: number;
  bodyLossDb: number;
  points: number;
  /** With the pendant's and the receiver's carriers inside the receive filter. */
  deliveredOwnRcu: number;
  deliveredSiteNetwork: number;
  /**
   * At the own receiver over the frequency draw's unit pairs, each unit calibrated, at the
   * first and the tenth year of ageing (`deliveredOwnRcuWithFrequency`).
   */
  deliveredOwnRcuCalibrated: { year1: number; year10: number };
  ownRcuRxP1Dbm: number;
  bestRcuRxP1Dbm: number;
}

export interface EcallCoverage {
  sensitivityDbm: number;
  attempts: number;
  criterion: string;
  receivers: { apartment: string; convergenceMedianDb: number }[];
  scenarios: CoverageScenario[];
  /** Share of the (point, height) pairs where the own receiver's cross-polar path is the lower. */
  crossPolarLowerFraction: number;
  /**
   * Share of the (point, height) pairs where the own receiver's path (the worse polarisation)
   * is lower with the interior doors closed than open.
   */
  closedDoorsLowerFraction: number;
  /** The frequency draw: how many unit pairs, and the ages in years they are scored at. */
  frequency: { pairs: number; years: number[] };
}

export interface Reflection {
  surface: string;
  point: Vec3;
  delayMs: number;
  levelDb: number;
}

export interface AcousticPath {
  path: string;
  label: string;
  distanceM: number;
  /** Room-local metres, origin at the room's south-west floor corner. */
  source: Vec3;
  receiver: Vec3;
  firstOrder: Reflection[];
  stiWideband: number;
  stiG711: number;
}

export interface BedroomAcoustics {
  bandsHz: number[];
  t30: number[];
  sabine: number[];
  eyring: number[];
  sizeM: Vec3;
  paths: AcousticPath[];
}

export interface SupervisedProcess {
  name: string;
  priority: number;
  policy: string;
  cpus: number[];
  critical: boolean;
  rationale: string;
}

export interface FieldWall {
  a: Vec2;
  b: Vec2;
  material: string;
}

export interface EcallFieldMeta {
  frequencyHz: number;
  heightsM: number[];
  nx: number;
  ny: number;
  dxM: number;
  originM: Vec2;
  /** pathGainDb = code * step + floor. */
  stepDb: number;
  floorDb: number;
  noData: number;
  txDbm: number;
  sensitivityDbm: number;
  receivers: { apartment: string; positionM: Vec3 }[];
  /** The receiver's cross-polar antenna axis; every cell holds the worse of it and the vertical. */
  crossPolarAxis: Vec3;
  /**
   * The interior-door sets solved ("open", "closed"); every cell holds the worse of them, and
   * the file names each one's runs (`inputs.doorSets`).
   */
  interiorDoors: string[];
  walls: FieldWall[];
  ceilingHeightM: number;
  binSha256: string;
}

export interface EcallField {
  meta: EcallFieldMeta;
  /** Per height: margin above sensitivity in dB per cell (NaN = no data), row-major from the south-west. */
  marginDb: Float32Array[];
  /** Per height: index into meta.receivers of the receiver with the best path. */
  serving: Uint8Array[];
}

export interface DevicesEvidence {
  coverage: EcallCoverage;
  acoustics: BedroomAcoustics;
  supervisor: SupervisedProcess[];
  field: EcallField;
}

function text(o: JsonObject, key: string, path: string): string {
  const v = o[key];
  if (typeof v !== 'string') throw invalid(`"${path}${key}" is missing or not text`);
  return v;
}

function numberList(o: JsonObject, key: string, path: string): number[] {
  return requireArray(o, key, path).map((v, i) => {
    if (typeof v !== 'number' || !Number.isFinite(v))
      throw invalid(`"${path}${key}[${i}]" is not a number`);
    return v;
  });
}

function vec(o: JsonObject, key: string, path: string, n: 2 | 3): number[] {
  const v = numberList(o, key, path);
  if (v.length !== n) throw invalid(`"${path}${key}" has ${v.length} values, expected ${n}`);
  return v;
}

const vec2 = (o: JsonObject, key: string, path: string) => vec(o, key, path, 2) as unknown as Vec2;
const vec3 = (o: JsonObject, key: string, path: string) => vec(o, key, path, 3) as unknown as Vec3;

function objectList(o: JsonObject, key: string, path: string): JsonObject[] {
  return requireArray(o, key, path).map((item, i) => {
    if (!isObject(item)) throw invalid(`"${path}${key}[${i}]" is not an object`);
    return item;
  });
}

/** A share in [0, 1]. */
function fraction(o: JsonObject, key: string, path: string): number {
  const v = requireNumber(o, key, path);
  if (v < 0 || v > 1) throw invalid(`"${path}${key}" is ${v}, not a share in [0, 1]`);
  return v;
}

/** The scenarios sweep heights, powers and body losses: every combination is there, once. */
function checkScenarioGrid(scenarios: readonly CoverageScenario[]): void {
  const values = (k: 'heightM' | 'txDbm' | 'bodyLossDb') => new Set(scenarios.map((s) => s[k]));
  const keys = new Set(scenarios.map((s) => `${s.heightM}/${s.txDbm}/${s.bodyLossDb}`));
  const grid = values('heightM').size * values('txDbm').size * values('bodyLossDb').size;
  if (scenarios.length === 0 || keys.size !== scenarios.length || keys.size !== grid)
    throw invalid(
      `ecall_coverage.json's ${scenarios.length} scenarios are not each height at each power and body loss once`,
    );
}

/** The ages the calibrated delivery is scored at, as its keys name them (calibratedYear1, ...10). */
const CALIBRATED_YEARS = [1, 10];

export function parseCoverage(data: unknown): EcallCoverage {
  if (!isObject(data)) throw invalid('ecall_coverage.json is not an object');
  const frequency = requireObject(data, 'frequency', '');
  const coverage: EcallCoverage = {
    sensitivityDbm: requireNumber(data, 'sensitivityDbm', ''),
    attempts: requireNumber(data, 'attempts', ''),
    criterion: text(data, 'criterion', ''),
    receivers: objectList(data, 'receivers', '').map((r, i) => ({
      apartment: text(r, 'apartment', `receivers[${i}].`),
      convergenceMedianDb: requireNumber(r, 'convergenceMedianDb', `receivers[${i}].`),
    })),
    scenarios: objectList(data, 'scenarios', '').map((s, i) => {
      const p = `scenarios[${i}].`;
      const calibrated = requireObject(s, 'deliveredOwnRcuWithFrequency', p);
      const at = `${p}deliveredOwnRcuWithFrequency.`;
      return {
        heightM: requireNumber(s, 'heightM', p),
        txDbm: requireNumber(s, 'txDbm', p),
        bodyLossDb: requireNumber(s, 'bodyLossDb', p),
        points: requireNumber(s, 'points', p),
        deliveredOwnRcu: fraction(s, 'deliveredOwnRcuFraction', p),
        deliveredSiteNetwork: fraction(s, 'deliveredSiteNetworkFraction', p),
        deliveredOwnRcuCalibrated: {
          year1: fraction(calibrated, 'calibratedYear1', at),
          year10: fraction(calibrated, 'calibratedYear10', at),
        },
        ownRcuRxP1Dbm: requireNumber(requireObject(s, 'ownRcuRxDbm', p), 'p1', `${p}ownRcuRxDbm.`),
        bestRcuRxP1Dbm: requireNumber(
          requireObject(s, 'bestRcuRxDbm', p),
          'p1',
          `${p}bestRcuRxDbm.`,
        ),
      };
    }),
    crossPolarLowerFraction: fraction(data, 'crossPolarLowerFraction', ''),
    closedDoorsLowerFraction: fraction(data, 'closedDoorsLowerFraction', ''),
    frequency: {
      pairs: requireNumber(frequency, 'pairs', 'frequency.'),
      years: objectList(frequency, 'byYear', 'frequency.').map((y, i) =>
        requireNumber(y, 'years', `frequency.byYear[${i}].`),
      ),
    },
  };
  checkScenarioGrid(coverage.scenarios);
  if (coverage.frequency.years.join() !== CALIBRATED_YEARS.join())
    throw invalid(
      `ecall_coverage.json scores the frequency at years ${coverage.frequency.years.join(', ')}, not ${CALIBRATED_YEARS.join(', ')}`,
    );
  return coverage;
}

export function parseAcoustics(data: unknown): BedroomAcoustics {
  if (!isObject(data)) throw invalid('bedroom_acoustics.json is not an object');
  const rt = requireObject(data, 'rt60', '');
  const room = requireObject(data, 'room', '');
  const bandsHz = numberList(data, 'bandsHz', '');
  const series = (k: string) => {
    const v = numberList(rt, k, 'rt60.');
    if (v.length !== bandsHz.length)
      throw invalid(`"rt60.${k}" has ${v.length} bands, expected ${bandsHz.length}`);
    return v;
  };
  return {
    bandsHz,
    t30: series('t30ImageSource'),
    sabine: series('sabine'),
    eyring: series('eyring'),
    sizeM: vec3(room, 'sizeM', 'room.'),
    paths: objectList(data, 'paths', '').map((p, i) => {
      const at = `paths[${i}].`;
      return {
        path: text(p, 'path', at),
        label: text(p, 'label', at),
        distanceM: requireNumber(p, 'distanceM', at),
        source: vec3(p, 'source', at),
        receiver: vec3(p, 'receiver', at),
        firstOrder: objectList(p, 'firstOrder', at).map((r, j) => ({
          surface: text(r, 'surface', `${at}firstOrder[${j}].`),
          point: vec3(r, 'point', `${at}firstOrder[${j}].`),
          delayMs: requireNumber(r, 'delayMs', `${at}firstOrder[${j}].`),
          levelDb: requireNumber(r, 'levelDb', `${at}firstOrder[${j}].`),
        })),
        stiWideband: requireNumber(p, 'stiWideband', at),
        stiG711: requireNumber(p, 'stiG711', at),
      };
    }),
  };
}

export function parseSupervisorPlan(data: unknown): SupervisedProcess[] {
  if (!isObject(data)) throw invalid('supervisor_rcu.json is not an object');
  return objectList(data, 'processes', '').map((p, i) => {
    const path = `processes[${i}].`;
    const critical = p.critical;
    if (critical !== undefined && typeof critical !== 'boolean')
      throw invalid(`"${path}critical" is not true/false`);
    return {
      name: text(p, 'name', path),
      priority: requireNumber(p, 'priority', path),
      policy: text(p, 'policy', path),
      cpus: p.cpus === undefined ? [] : numberList(p, 'cpus', path),
      critical: critical === true,
      rationale: p.rationale === undefined ? '' : withoutAuditIds(text(p, 'rationale', path)),
    };
  });
}

/** A plan's words as the site shows them: without internal audit references (", docs/audit E-09"). */
export function withoutAuditIds(s: string): string {
  return s.replace(/,\s*docs\/audit\s+[A-Z]+-\d+/g, '');
}

/** An antenna axis as captions print it, e.g. "0.71, 0.71, 0". */
export function axisText(axis: readonly number[]): string {
  return axis.map((c) => (Math.abs(c) < 5e-3 ? '0' : c.toFixed(2))).join(', ');
}

/** `pathGainDb = code * STEP + FLOOR`: the quantisation written by tools/radio/export_field.py. */
const FIELD_STEP_DB = 0.5;
const FIELD_FLOOR_DB = -140;

export function parseFieldMeta(data: unknown): EcallFieldMeta {
  if (!isObject(data)) throw invalid('ecall_field.json is not an object');
  const grid = requireObject(data, 'grid', '');
  const enc = requireObject(data, 'encoding', '');
  const link = requireObject(data, 'link', '');
  const polar = requireObject(data, 'polarisation', '');
  const pg = text(enc, 'pathGainDb', 'encoding.');
  if (pg !== `code * ${FIELD_STEP_DB} + (${FIELD_FLOOR_DB.toFixed(1)})`)
    throw invalid(`ecall_field.json: unknown path-gain encoding "${pg}"`);
  const sha = data.binSha256;
  if (typeof sha !== 'string' || !/^[0-9a-f]{64}$/.test(sha))
    throw invalid('"binSha256" is missing');
  const doors = requireObject(data, 'interiorDoors', '');
  const interiorDoors = requireArray(doors, 'sets', 'interiorDoors.').map((v, i) => {
    if (typeof v !== 'string' || !v)
      throw invalid(`"interiorDoors.sets[${i}]" is not a door state`);
    return v;
  });
  if (interiorDoors.length === 0 || new Set(interiorDoors).size !== interiorDoors.length)
    throw invalid(`"interiorDoors.sets" is not a list of distinct door states`);
  // The map is the worse of exactly the door sets whose runs the file names.
  const solved = objectList(requireObject(data, 'inputs', ''), 'doorSets', 'inputs.').map((d, i) =>
    text(d, 'interiorDoors', `inputs.doorSets[${i}].`),
  );
  if (solved.join() !== interiorDoors.join())
    throw invalid(
      `ecall_field.json is the worse of the doors ${interiorDoors.join(', ')}, but names the runs of ${solved.join(', ') || 'none'}`,
    );
  return {
    frequencyHz: requireNumber(data, 'frequencyHz', ''),
    heightsM: numberList(data, 'heightsM', ''),
    nx: requireNumber(grid, 'nx', 'grid.'),
    ny: requireNumber(grid, 'ny', 'grid.'),
    dxM: requireNumber(grid, 'dxM', 'grid.'),
    originM: vec2(grid, 'originM', 'grid.'),
    stepDb: FIELD_STEP_DB,
    floorDb: FIELD_FLOOR_DB,
    noData: requireNumber(enc, 'noData', 'encoding.'),
    txDbm: requireNumber(link, 'txDbm', 'link.'),
    sensitivityDbm: requireNumber(link, 'sensitivityDbm', 'link.'),
    receivers: objectList(data, 'receivers', '').map((r, i) => ({
      apartment: text(r, 'apartment', `receivers[${i}].`),
      positionM: vec3(r, 'positionM', `receivers[${i}].`),
    })),
    crossPolarAxis: vec3(polar, 'crossPolar', 'polarisation.'),
    interiorDoors,
    walls: objectList(data, 'walls', '').map((w, i) => ({
      a: vec2(w, 'a', `walls[${i}].`),
      b: vec2(w, 'b', `walls[${i}].`),
      material: text(w, 'material', `walls[${i}].`),
    })),
    ceilingHeightM: requireNumber(data, 'ceilingHeightM', ''),
    binSha256: sha,
  };
}

/** Decode ecall_field.bin against its metadata into margins above sensitivity. */
export function decodeField(meta: EcallFieldMeta, bytes: Uint8Array): EcallField {
  const cells = meta.nx * meta.ny;
  if (bytes.length !== meta.heightsM.length * cells * 2)
    throw invalid(
      `ecall_field.bin has ${bytes.length} bytes, expected ${meta.heightsM.length * cells * 2}`,
    );
  const marginDb: Float32Array[] = [];
  const serving: Uint8Array[] = [];
  for (let h = 0; h < meta.heightsM.length; h++) {
    const m = new Float32Array(cells);
    const s = new Uint8Array(cells);
    for (let c = 0; c < cells; c++) {
      const code = bytes[2 * (h * cells + c)] ?? meta.noData;
      s[c] = bytes[2 * (h * cells + c) + 1] ?? 0;
      m[c] =
        code === meta.noData
          ? Number.NaN
          : meta.txDbm + code * meta.stepDb + meta.floorDb - meta.sensitivityDbm;
    }
    marginDb.push(m);
    serving.push(s);
  }
  return { meta, marginDb, serving };
}

/** The scenario the panel headlines: the hardest case, a person lying on the floor at the
 * compliant +10 dBm with the largest body loss swept. */
export function hardestCoverage(c: EcallCoverage): CoverageScenario | null {
  const floor = Math.min(...c.scenarios.map((s) => s.heightM));
  const worst = Math.max(...c.scenarios.map((s) => s.bodyLossDb));
  const tx = Math.min(...c.scenarios.map((s) => s.txDbm));
  return (
    c.scenarios.find((s) => s.heightM === floor && s.bodyLossDb === worst && s.txDbm === tx) ?? null
  );
}

/** One pendant height of the delivery table. */
export interface DeliveryRow {
  heightM: number;
  /** At the own receiver, each unit's carrier calibrated: the lower of the years scored. */
  delivered: number;
  /** The 1st percentile of the power at the own receiver over the height's points. */
  ownRcuRxP1Dbm: number;
  /** That percentile above the receiver's sensitivity. */
  marginDb: number;
}

/**
 * The delivery table: each pendant height (lowest first) at the compliant power (the lowest
 * swept) with the largest body loss swept, as the hardest case is chosen.
 */
export function deliveryTable(c: EcallCoverage): {
  txDbm: number;
  bodyLossDb: number;
  rows: DeliveryRow[];
} {
  const txDbm = Math.min(...c.scenarios.map((s) => s.txDbm));
  const bodyLossDb = Math.max(...c.scenarios.map((s) => s.bodyLossDb));
  const rows = c.scenarios
    .filter((s) => s.txDbm === txDbm && s.bodyLossDb === bodyLossDb)
    .sort((a, b) => a.heightM - b.heightM)
    .map((s) => ({
      heightM: s.heightM,
      delivered: Math.min(s.deliveredOwnRcuCalibrated.year1, s.deliveredOwnRcuCalibrated.year10),
      ownRcuRxP1Dbm: s.ownRcuRxP1Dbm,
      marginDb: s.ownRcuRxP1Dbm - c.sensitivityDbm,
    }));
  return { txDbm, bodyLossDb, rows };
}
