/**
 * `vigil-mapreplay/2` on the website: the robot's onboarding mapping run
 * (vigil-contract `mapreplay.rs`, the writer's definition).
 *
 * A manifest (`<name>.json`) beside a little-endian payload of named
 * sections, and the run's `SiteMap` (whose `mesh` names the surface file).
 * Every element carries the time it was first measured, so the view
 * reveals the map as the robot built it from one time uniform:
 *  - poses: f32 t, x, y, yaw (the robot's own estimate, map frame);
 *  - keyframes: f32 t, x, y, yaw, u32 lidar first/count, depth first/count
 *    (the batches, at the final loop-closed pose);
 *  - lidar: i16 x_mm, i16 y_mm per point, in keyframe order;
 *  - depth: i16 x_mm, y_mm, z_mm per new-surface D435 point, keyframe order;
 *  - grid: u8 state (0 unknown, 1 free, 2 occupied), u16 first-seen in
 *    tenths of a second (65535: never).
 * The mesh file: u32 vertices, u32 triangles, per vertex i16 x, y, z mm and
 * u16 first-seen (0.1 s), then u16 (≤ 65 535 vertices) or u32 indices.
 *
 * Pure: parsing, validation and decoding; no three.js, no fetch.
 */
import type { MapReplayManifest, OccupancyGrid, ReplaySection, RobotSpec } from '@/data/contract';
import type { Vec3 } from '@/lib/vec';

export const MAP_REPLAY_FORMAT = 'vigil-mapreplay/2';
export const NEVER_DS = 65535;

export interface ReplayData {
  manifest: MapReplayManifest;
  /** Per pose: t, x, y, yaw. */
  poses: Float32Array;
  /** Per keyframe: t, x, y, yaw (final pose). */
  keyframes: Float32Array;
  /** Per keyframe: lidar first, lidar count, depth first, depth count. */
  keyframeBatches: Uint32Array;
  /** Per LiDAR point: x, y (metres, map frame). */
  lidarXY: Float32Array;
  /** Per LiDAR point: its keyframe's time, s. */
  lidarT: Float32Array;
  /** Per depth point: x, y, z (metres, map frame); empty without the depth camera. */
  depthXYZ: Float32Array;
  /** Per depth point: its keyframe's time, s. */
  depthT: Float32Array;
  /** Per grid cell: 0 unknown, 1 free, 2 occupied. */
  gridState: Uint8Array;
  /** Per grid cell: first-seen time, s (Infinity: never). */
  gridT: Float32Array;
}

function fail(msg: string): never {
  throw new Error(`mapping replay: ${msg}`);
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

/** A manifest from JSON, checked field by field (throws on the first problem). */
export function parseReplayManifest(data: unknown): MapReplayManifest {
  if (!isObject(data)) fail('manifest is not an object');
  const format = str(data.format, 'format');
  if (format !== MAP_REPLAY_FORMAT) fail(`format "${format}", expected "${MAP_REPLAY_FORMAT}"`);
  const sectionsRaw = data.sections;
  if (!Array.isArray(sectionsRaw)) fail('sections is not a list');
  const sections: ReplaySection[] = sectionsRaw.map((s: unknown, i) => {
    if (!isObject(s)) fail(`section ${i} is not an object`);
    return {
      name: str(s.name, `sections[${i}].name`),
      offset: num(s.offset, `sections[${i}].offset`),
      bytes: num(s.bytes, `sections[${i}].bytes`),
      count: num(s.count, `sections[${i}].count`),
    };
  });
  const g = data.grid;
  if (!isObject(g)) fail('grid is not an object');
  const origin = g.origin;
  if (!Array.isArray(origin) || origin.length !== 2) fail('grid.origin is not a point');
  const robot = data.robot;
  if (!isObject(robot) || typeof robot.baseDiameterM !== 'number') fail('robot is not a RobotSpec');
  const prov = data.provenance;
  if (!isObject(prov)) fail('provenance is missing');
  const inputs = prov.inputs;
  if (!Array.isArray(inputs)) fail('provenance.inputs is not a list');
  return {
    format,
    spaceId: str(data.spaceId, 'spaceId'),
    robot: robot as unknown as RobotSpec,
    durationS: num(data.durationS, 'durationS'),
    lidarHeightM: num(data.lidarHeightM, 'lidarHeightM'),
    sitemapFile: str(data.sitemapFile, 'sitemapFile'),
    sitemapSha256: str(data.sitemapSha256, 'sitemapSha256'),
    payload: str(data.payload, 'payload'),
    payloadSha256: str(data.payloadSha256, 'payloadSha256'),
    payloadBytes: num(data.payloadBytes, 'payloadBytes'),
    sections,
    grid: {
      origin: [num(origin[0], 'grid.origin'), num(origin[1], 'grid.origin')],
      res: num(g.res, 'grid.res'),
      w: num(g.w, 'grid.w'),
      h: num(g.h, 'grid.h'),
    },
    provenance: {
      command: str(prov.command, 'provenance.command'),
      commit: str(prov.commit, 'provenance.commit'),
      inputs: inputs.map((p: unknown, i) => {
        if (!Array.isArray(p) || p.length !== 2) fail(`provenance.inputs[${i}] is not a pair`);
        return [str(p[0], 'input name'), str(p[1], 'input sha256')] as [string, string];
      }),
      tag: str(prov.tag, 'provenance.tag'),
    },
    objects: (Array.isArray(data.objects) ? data.objects : []).map((o: unknown, i) => {
      if (!isObject(o)) fail(`objects[${i}] is not an object`);
      if (typeof o.needsConfirmation !== 'boolean' || typeof o.frontMeasured !== 'boolean')
        fail(`objects[${i}] lacks its confirmation or front flag`);
      return {
        id: str(o.id, `objects[${i}].id`),
        firstSeenS: num(o.firstSeenS, `objects[${i}].firstSeenS`),
        classifiedS: num(o.classifiedS, `objects[${i}].classifiedS`),
        confidence: num(o.confidence, `objects[${i}].confidence`),
        needsConfirmation: o.needsConfirmation,
        frontMeasured: o.frontMeasured,
      };
    }),
  };
}

const RECORD: Record<string, number> = { poses: 16, keyframes: 32, lidar: 4, depth: 6, grid: 3 };

function section(m: MapReplayManifest, payload: ArrayBuffer, name: string): DataView {
  const s = m.sections.find((x) => x.name === name);
  if (!s) fail(`no "${name}" section`);
  if (s.offset + s.bytes > payload.byteLength) fail(`section "${name}" runs past the payload`);
  const rec = RECORD[name];
  if (rec !== undefined && s.bytes !== s.count * rec)
    fail(`section "${name}": ${s.bytes} bytes for ${s.count} records of ${rec}`);
  return new DataView(payload, s.offset, s.bytes);
}

/** Decode the payload's sections (sizes checked against the manifest). */
export function decodeReplay(manifest: MapReplayManifest, payload: ArrayBuffer): ReplayData {
  if (payload.byteLength !== manifest.payloadBytes)
    fail(`payload has ${payload.byteLength} bytes, the manifest says ${manifest.payloadBytes}`);
  const pv = section(manifest, payload, 'poses');
  const nPoses = pv.byteLength / 16;
  const poses = new Float32Array(nPoses * 4);
  for (let i = 0; i < nPoses * 4; i++) poses[i] = pv.getFloat32(i * 4, true);
  const kv = section(manifest, payload, 'keyframes');
  const nKf = kv.byteLength / 32;
  const keyframes = new Float32Array(nKf * 4);
  const keyframeBatches = new Uint32Array(nKf * 4);
  for (let k = 0; k < nKf; k++) {
    for (let j = 0; j < 4; j++) {
      keyframes[k * 4 + j] = kv.getFloat32(k * 32 + j * 4, true);
      keyframeBatches[k * 4 + j] = kv.getUint32(k * 32 + 16 + j * 4, true);
    }
  }
  const lv = section(manifest, payload, 'lidar');
  const nPts = lv.byteLength / 4;
  const lidarXY = new Float32Array(nPts * 2);
  for (let i = 0; i < nPts * 2; i++) lidarXY[i] = lv.getInt16(i * 2, true) / 1000;
  const hasDepth = manifest.sections.some((s) => s.name === 'depth');
  const dv = hasDepth ? section(manifest, payload, 'depth') : null;
  const nDepth = dv ? dv.byteLength / 6 : 0;
  const depthXYZ = new Float32Array(nDepth * 3);
  for (let i = 0; i < nDepth * 3; i++) depthXYZ[i] = (dv?.getInt16(i * 2, true) ?? 0) / 1000;
  // Each point takes its keyframe's time; the batches must tile both sections.
  const lidarT = new Float32Array(nPts);
  const depthT = new Float32Array(nDepth);
  for (let k = 0; k < nKf; k++) {
    const t = keyframes[k * 4] ?? 0;
    const [lf, lc, df, dc] = [0, 1, 2, 3].map((j) => keyframeBatches[k * 4 + j] ?? 0) as [
      number,
      number,
      number,
      number,
    ];
    if (lf + lc > nPts || df + dc > nDepth) fail(`keyframe ${k}'s batch runs past its section`);
    lidarT.fill(t, lf, lf + lc);
    depthT.fill(t, df, df + dc);
  }
  const gv = section(manifest, payload, 'grid');
  const nCells = gv.byteLength / 3;
  if (nCells !== manifest.grid.w * manifest.grid.h) fail('grid cells are not w·h');
  const gridState = new Uint8Array(nCells);
  const gridT = new Float32Array(nCells);
  for (let i = 0; i < nCells; i++) {
    gridState[i] = gv.getUint8(i * 3);
    const ds = gv.getUint16(i * 3 + 1, true);
    gridT[i] = ds === NEVER_DS ? Infinity : ds / 10;
  }
  return {
    manifest,
    poses,
    keyframes,
    keyframeBatches,
    lidarXY,
    lidarT,
    depthXYZ,
    depthT,
    gridState,
    gridT,
  };
}

/** An occupancy grid as the map layers draw it: per cell its state and first-seen time. */
export interface GridData {
  /** Corner of cell (0, 0), metres, map frame. */
  origin: [number, number];
  res: number;
  w: number;
  h: number;
  /** Per cell: 0 unknown, 1 free, 2 occupied (row-major, y·w + x). */
  state: Uint8Array;
  /** Per cell: first-seen time, s (Infinity: never). */
  time: Float32Array;
}

/** The replay's grid. */
export function replayGrid(d: ReplayData): GridData {
  const g = d.manifest.grid;
  return {
    origin: [g.origin[0], g.origin[1]],
    res: g.res,
    w: g.w,
    h: g.h,
    state: d.gridState,
    time: d.gridT,
  };
}

/**
 * A SiteMap's run-length occupancy (`u3,f2,o1`, row-major from `origin`),
 * every cell seen at time 0: the map's final state, without its replay.
 */
export function decodeOccupancy(o: OccupancyGrid): GridData {
  const n = o.w * o.h;
  const state = new Uint8Array(n);
  let i = 0;
  if (o.cells.length > 0) {
    for (const run of o.cells.split(',')) {
      const s = { u: 0, f: 1, o: 2 }[run[0] ?? ''];
      const count = Number(run.slice(1));
      if (s === undefined || !Number.isInteger(count) || count <= 0)
        fail(`occupancy: bad run "${run}"`);
      if (i + count > n) fail(`occupancy: runs exceed ${o.w}×${o.h} cells`);
      state.fill(s, i, i + count);
      i += count;
    }
  }
  if (i !== n) fail(`occupancy: runs cover ${i} of ${n} cells`);
  const time = new Float32Array(n);
  for (let k = 0; k < n; k++) time[k] = state[k] === 0 ? Infinity : 0;
  return { origin: [o.origin[0], o.origin[1]], res: o.res, w: o.w, h: o.h, state, time };
}

/**
 * The eight corners (map frame, floor to `heightM`) of the box over the
 * grid's known cells, free or occupied, at their final state: what the
 * camera frames, so the unknown margin around a mapped apartment does not
 * shrink it, and the shot holds still while a replay plays. With no known
 * cell, the whole grid.
 */
export function knownCorners(g: GridData, heightM: number): Vec3[] {
  let [x0, y0, x1, y1] = [g.w, g.h, -1, -1];
  for (let y = 0; y < g.h; y++) {
    for (let x = 0; x < g.w; x++) {
      if (g.state[y * g.w + x] !== 0) {
        x0 = Math.min(x0, x);
        x1 = Math.max(x1, x);
        y0 = Math.min(y0, y);
        y1 = Math.max(y1, y);
      }
    }
  }
  if (x1 < 0) [x0, y0, x1, y1] = [0, 0, g.w - 1, g.h - 1];
  const [ox, oy] = g.origin;
  const [minX, minY] = [ox + x0 * g.res, oy + y0 * g.res];
  const [maxX, maxY] = [ox + (x1 + 1) * g.res, oy + (y1 + 1) * g.res];
  return [0, heightM].flatMap((z): Vec3[] => [
    [minX, minY, z],
    [maxX, minY, z],
    [maxX, maxY, z],
    [minX, maxY, z],
  ]);
}

export interface MeshData {
  /** Per vertex: x, y, z (metres, map frame). */
  positions: Float32Array;
  /** Per vertex: first-seen time, s (Infinity: never). */
  firstSeen: Float32Array;
  /** Triangle vertex indices, three per triangle. */
  index: Uint16Array | Uint32Array;
}

/** Decode the site map's mesh file (its sha256 is checked by the caller against `SiteMap.mesh`). */
export function decodeMesh(buf: ArrayBuffer): MeshData {
  const v = new DataView(buf);
  if (buf.byteLength < 8) fail('mesh: no header');
  const nv = v.getUint32(0, true);
  const nt = v.getUint32(4, true);
  const narrow = nv <= 65535;
  const need = 8 + nv * 8 + nt * 3 * (narrow ? 2 : 4);
  if (buf.byteLength !== need)
    fail(`mesh: ${buf.byteLength} bytes for ${nv} vertices and ${nt} triangles (${need})`);
  const positions = new Float32Array(nv * 3);
  const firstSeen = new Float32Array(nv);
  for (let i = 0; i < nv; i++) {
    const o = 8 + i * 8;
    positions[3 * i] = v.getInt16(o, true) / 1000;
    positions[3 * i + 1] = v.getInt16(o + 2, true) / 1000;
    positions[3 * i + 2] = v.getInt16(o + 4, true) / 1000;
    const ds = v.getUint16(o + 6, true);
    firstSeen[i] = ds === NEVER_DS ? Infinity : ds / 10;
  }
  const base = 8 + nv * 8;
  const index = narrow ? new Uint16Array(nt * 3) : new Uint32Array(nt * 3);
  for (let i = 0; i < nt * 3; i++) {
    const k = narrow ? v.getUint16(base + i * 2, true) : v.getUint32(base + i * 4, true);
    if (k >= nv) fail(`mesh: index ${k} past ${nv} vertices`);
    index[i] = k;
  }
  return { positions, firstSeen, index };
}

/** The robot's pose estimate at time t (linear between poses; yaw unwrapped). */
export function poseAt(
  poses: Float32Array,
  t: number,
  out: [number, number, number],
): [number, number, number] {
  const n = poses.length / 4;
  const at = (i: number) => poses[i] ?? 0;
  const copy = (k: number) => {
    out[0] = at(k * 4 + 1);
    out[1] = at(k * 4 + 2);
    out[2] = at(k * 4 + 3);
    return out;
  };
  if (n === 0) {
    out[0] = 0;
    out[1] = 0;
    out[2] = 0;
    return out;
  }
  if (t <= at(0)) return copy(0);
  let lo = 0;
  let hi = n - 1;
  if (t >= at(hi * 4)) return copy(hi);
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (at(mid * 4) <= t) lo = mid;
    else hi = mid;
  }
  const t0 = at(lo * 4);
  const t1 = at(hi * 4);
  const f = t1 > t0 ? (t - t0) / (t1 - t0) : 0;
  out[0] = at(lo * 4 + 1) + f * (at(hi * 4 + 1) - at(lo * 4 + 1));
  out[1] = at(lo * 4 + 2) + f * (at(hi * 4 + 2) - at(lo * 4 + 2));
  let dy = at(hi * 4 + 3) - at(lo * 4 + 3);
  if (dy > Math.PI) dy -= 2 * Math.PI;
  if (dy < -Math.PI) dy += 2 * Math.PI;
  out[2] = at(lo * 4 + 3) + f * dy;
  return out;
}

/** Lower-case hex sha256 of a buffer (Web Crypto). */
export async function sha256Hex(buf: ArrayBuffer): Promise<string> {
  const d = await crypto.subtle.digest('SHA-256', buf);
  return Array.from(new Uint8Array(d), (b) => b.toString(16).padStart(2, '0')).join('');
}
