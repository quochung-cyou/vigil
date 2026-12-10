/**
 * `vigil-pointcloud/1` on the website: what a depth sensor measured, frame
 * by frame (vigil-contract `pointcloud.rs`, the writers' definition).
 *
 * A manifest (`<name>.json`, typed by ts-rs) beside a payload (`<name>.bin`)
 * of 8-byte little-endian records: x, y, z as i16 steps of `unitM` from
 * `origin` (world frame: x east, y north, z up), a class byte (index into
 * `classNames`, what the product segmented) and an intensity byte (the
 * sensor's own return, as `intensity` says).
 *
 * Read on the GPU as four int16 per point: x, y, z and the class and
 * intensity bytes as one little-endian int16 (class + 256 · intensity,
 * wrapped to signed). The shader undoes that exactly (integers below 2²⁴
 * are exact in float32).
 *
 * Pure: parsing, validation and lookups; no three.js, no fetch.
 */
import type { PointCloudFrame, PointCloudManifest } from '@/data/contract';
import { frameIndexAtOrBefore } from '@/data/perception/frameLookup';

export const POINT_CLOUD_FORMAT = 'vigil-pointcloud/1';
export const POINT_RECORD_BYTES = 8;
/** int16 values per record on the GPU (x, y, z, class|intensity). */
export const RECORD_INT16 = POINT_RECORD_BYTES / 2;

export type { PointCloudFrame, PointCloudManifest };

function fail(msg: string): never {
  throw new Error(`point cloud: ${msg}`);
}

function isObject(v: unknown): v is Record<string, unknown> {
  return v !== null && typeof v === 'object' && !Array.isArray(v);
}

function num(v: unknown, what: string): number {
  if (typeof v !== 'number' || !Number.isFinite(v)) fail(`${what} is not a number`);
  return v;
}

function str(v: unknown, what: string): string {
  if (typeof v !== 'string') fail(`${what} is not a string`);
  return v;
}

function vec3(v: unknown, what: string): [number, number, number] {
  if (!Array.isArray(v) || v.length !== 3) fail(`${what} is not a 3-vector`);
  return [num(v[0], what), num(v[1], what), num(v[2], what)];
}

/** A manifest from JSON, checked field by field (throws on the first problem). */
export function parsePointCloudManifest(data: unknown): PointCloudManifest {
  if (!isObject(data)) fail('manifest is not an object');
  const format = str(data.format, 'format');
  if (format !== POINT_CLOUD_FORMAT) fail(`format "${format}", expected "${POINT_CLOUD_FORMAT}"`);
  const classNames = data.classNames;
  if (!Array.isArray(classNames) || !classNames.every((c) => typeof c === 'string'))
    fail('classNames is not a list of names');
  const framesRaw = data.frames;
  if (!Array.isArray(framesRaw)) fail('frames is not a list');
  const frames: PointCloudFrame[] = framesRaw.map((f: unknown, i) => {
    if (!isObject(f)) fail(`frame ${i} is not an object`);
    return {
      t: num(f.t, `frames[${i}].t`),
      offset: num(f.offset, `frames[${i}].offset`),
      count: num(f.count, `frames[${i}].count`),
      sensorPosition: vec3(f.sensorPosition, `frames[${i}].sensorPosition`),
      sensorAxis: vec3(f.sensorAxis, `frames[${i}].sensorAxis`),
    };
  });
  const unitM = num(data.unitM, 'unitM');
  if (!(unitM > 0)) fail(`unitM ${unitM} must be positive`);
  return {
    format,
    sensorId: str(data.sensorId, 'sensorId'),
    sensorPart: str(data.sensorPart, 'sensorPart'),
    source: str(data.source, 'source'),
    recording: str(data.recording, 'recording'),
    recordingSha256: str(data.recordingSha256, 'recordingSha256'),
    payload: str(data.payload, 'payload'),
    payloadSha256: str(data.payloadSha256, 'payloadSha256'),
    payloadBytes: num(data.payloadBytes, 'payloadBytes'),
    unitM,
    origin: vec3(data.origin, 'origin'),
    classNames,
    intensity: str(data.intensity, 'intensity'),
    frames,
  };
}

/**
 * Problems with a manifest against its payload: size, frame ranges in time
 * order and inside the payload, class bytes inside `classNames` (the same
 * checks as vigil-contract's `point_cloud_problems`). Empty when consistent.
 */
export function pointCloudProblems(m: PointCloudManifest, payload: ArrayBuffer): string[] {
  const out: string[] = [];
  if (payload.byteLength !== m.payloadBytes)
    out.push(`payloadBytes ${m.payloadBytes} but the payload has ${payload.byteLength}`);
  if (payload.byteLength % POINT_RECORD_BYTES !== 0)
    out.push(
      `payload of ${payload.byteLength} bytes is not whole ${POINT_RECORD_BYTES}-byte records`,
    );
  const records = Math.floor(payload.byteLength / POINT_RECORD_BYTES);
  let lastT = -Infinity;
  m.frames.forEach((f, i) => {
    if (f.t < lastT) out.push(`frame ${i} at ${f.t} s is before the previous frame`);
    lastT = f.t;
    if (!Number.isInteger(f.offset) || !Number.isInteger(f.count) || f.offset < 0 || f.count < 0)
      out.push(`frame ${i} has a bad range`);
    else if (f.offset + f.count > records)
      out.push(
        `frame ${i} ends at record ${f.offset + f.count}, past the ${records} in the payload`,
      );
  });
  const bytes = new Uint8Array(payload, 0, records * POINT_RECORD_BYTES);
  const classes = m.classNames.length;
  for (let i = 0; i < records; i += 1) {
    const c = bytes[i * POINT_RECORD_BYTES + 6] ?? 0;
    if (c >= classes) {
      out.push(`record ${i} has class ${c}, beyond the ${classes} class names`);
      break;
    }
  }
  return out;
}

/** The most points any frame has: the capacity of the GPU buffer. */
export function maxFramePoints(m: PointCloudManifest): number {
  return m.frames.reduce((max, f) => Math.max(max, f.count), 0);
}

/** Mean points per frame (frames with points). */
export function meanFramePoints(m: PointCloudManifest): number {
  const withPoints = m.frames.filter((f) => f.count > 0);
  if (withPoints.length === 0) return 0;
  return withPoints.reduce((s, f) => s + f.count, 0) / withPoints.length;
}

/**
 * Angular spacing of the sensor's points, rad: its field of view spread
 * over the points a frame holds (√(solid angle / points)). With the range
 * this gives each dot the footprint of one measurement.
 */
export function angularPitchRad(fovDeg: readonly [number, number], pointsPerFrame: number): number {
  if (!(pointsPerFrame > 0)) return 0;
  const h = (fovDeg[0] * Math.PI) / 180;
  const v = (fovDeg[1] * Math.PI) / 180;
  return Math.sqrt((h * v) / pointsPerFrame);
}

/** Index of the frame measured at or before recording time `t` (−1 before the first). */
export function cloudFrameAt(m: PointCloudManifest, t: number): number {
  return frameIndexAtOrBefore(m.frames, t);
}

/** World coordinates of record `i` (tests and tools; the GPU does this itself). */
export function recordWorld(
  m: PointCloudManifest,
  payload: ArrayBuffer,
  i: number,
): { p: [number, number, number]; cls: number; intensity: number } {
  const view = new DataView(payload, i * POINT_RECORD_BYTES, POINT_RECORD_BYTES);
  return {
    p: [
      m.origin[0] + view.getInt16(0, true) * m.unitM,
      m.origin[1] + view.getInt16(2, true) * m.unitM,
      m.origin[2] + view.getInt16(4, true) * m.unitM,
    ],
    cls: view.getUint8(6),
    intensity: view.getUint8(7),
  };
}

/** The class and intensity bytes from the record's fourth int16, as the shader decodes them. */
export function decodeClassIntensity(packed: number): { cls: number; intensity: number } {
  const w = packed < 0 ? packed + 65536 : packed;
  const intensity = Math.floor(w / 256);
  return { cls: w - 256 * intensity, intensity };
}
