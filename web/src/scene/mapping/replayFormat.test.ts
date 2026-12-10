import { describe, expect, it } from 'vitest';
import {
  decodeMesh,
  decodeOccupancy,
  decodeReplay,
  knownCorners,
  parseReplayManifest,
  poseAt,
  replayGrid,
} from './replayFormat';

/** A v2 payload built the way vigil_mapping::replay::encode writes it. */
function build() {
  const poses: [number, number, number, number][] = [
    [0, 0, 0, 0],
    [1, 0.3, 0, 0.5],
  ];
  // Keyframes: t, x, y, yaw; then lidar first/count, depth first/count.
  const keyframes: [number, number, number, number, number, number, number, number][] = [
    [0, 0, 0, 0, 0, 2, 0, 1],
    [1, 0.3, 0, 0.5, 2, 1, 1, 1],
  ];
  const lidar: [number, number][] = [
    [1.234, -0.5],
    [2.0, 1.0],
    [0.5, 0.25],
  ];
  const depth: [number, number, number][] = [
    [0.1, 0.2, 0.3],
    [1.0, -1.0, 0.5],
  ];
  const grid: [number, number][] = [
    [1, 5],
    [2, 10],
    [0, 65535],
    [1, 0],
  ];
  const sizes = [
    poses.length * 16,
    keyframes.length * 32,
    lidar.length * 4,
    depth.length * 6,
    grid.length * 3,
  ];
  const bytes = sizes.reduce((a, b) => a + b, 0);
  const buf = new ArrayBuffer(bytes);
  const v = new DataView(buf);
  let o = 0;
  for (const p of poses) {
    for (const x of p) {
      v.setFloat32(o, x, true);
      o += 4;
    }
  }
  for (const k of keyframes) {
    for (let j = 0; j < 4; j++) v.setFloat32(o + j * 4, k[j] ?? 0, true);
    for (let j = 4; j < 8; j++) v.setUint32(o + j * 4, k[j] ?? 0, true);
    o += 32;
  }
  for (const [x, y] of lidar) {
    v.setInt16(o, Math.round(x * 1000), true);
    v.setInt16(o + 2, Math.round(y * 1000), true);
    o += 4;
  }
  for (const p of depth) {
    p.forEach((c, j) => v.setInt16(o + j * 2, Math.round(c * 1000), true));
    o += 6;
  }
  for (const [s, ds] of grid) {
    v.setUint8(o, s);
    v.setUint16(o + 1, ds, true);
    o += 3;
  }
  const names = ['poses', 'keyframes', 'lidar', 'depth', 'grid'];
  const counts = [poses.length, keyframes.length, lidar.length, depth.length, grid.length];
  let offset = 0;
  const sections = names.map((name, i) => {
    const s = { name, offset, bytes: sizes[i] ?? 0, count: counts[i] ?? 0 };
    offset += s.bytes;
    return s;
  });
  const manifest = {
    format: 'vigil-mapreplay/2',
    spaceId: 'night',
    robot: { name: 'Vigil care robot', baseDiameterM: 0.46, baseHeightM: 0.34 },
    durationS: 1,
    lidarHeightM: 0.3,
    sitemapFile: 'm_sitemap.json',
    sitemapSha256: '',
    payload: 'm.bin',
    payloadSha256: '',
    payloadBytes: bytes,
    sections,
    grid: { origin: [-1, -1], res: 0.04, w: 2, h: 2 },
    provenance: {
      command: 'vigil_map_run',
      commit: 'abc',
      inputs: [['layout', 'f00']],
      tag: 'measured',
    },
    objects: [],
  };
  return { manifest, buf };
}

/** A two-triangle mesh file as vigil_mapping::replay::mesh_bytes writes it. */
function meshFile(): ArrayBuffer {
  const verts: [number, number, number, number][] = [
    [0, 0, 0, 0],
    [1, 0, 0, 12],
    [0, 1, 0.5, 65535],
    [1, 1, 0.5, 30],
  ];
  const tris = [0, 1, 2, 1, 3, 2];
  const buf = new ArrayBuffer(8 + verts.length * 8 + tris.length * 2);
  const v = new DataView(buf);
  v.setUint32(0, verts.length, true);
  v.setUint32(4, tris.length / 3, true);
  verts.forEach(([x, y, z, ds], i) => {
    const o = 8 + i * 8;
    v.setInt16(o, x * 1000, true);
    v.setInt16(o + 2, y * 1000, true);
    v.setInt16(o + 4, z * 1000, true);
    v.setUint16(o + 6, ds, true);
  });
  tris.forEach((k, i) => v.setUint16(8 + verts.length * 8 + i * 2, k, true));
  return buf;
}

describe('mapping replay format', () => {
  it('decodes poses, keyframe batches, LiDAR, depth and the grid', () => {
    const { manifest, buf } = build();
    const d = decodeReplay(parseReplayManifest(manifest), buf);
    expect(d.poses.length).toBe(8);
    expect(d.keyframes.length).toBe(8);
    expect(d.lidarXY[0]).toBeCloseTo(1.234, 3);
    expect(d.lidarXY[1]).toBeCloseTo(-0.5, 3);
    // Points take their keyframe's time: two in the first batch, one in the second.
    expect(Array.from(d.lidarT)).toEqual([0, 0, 1]);
    expect(d.depthXYZ[5]).toBeCloseTo(0.5, 3);
    expect(Array.from(d.depthT)).toEqual([0, 1]);
    expect(Array.from(d.gridState)).toEqual([1, 2, 0, 1]);
    expect(d.gridT[0]).toBeCloseTo(0.5, 6);
    expect(d.gridT[2]).toBe(Infinity);
  });

  it('rejects a wrong format, a short payload and a batch past its section', () => {
    const { manifest, buf } = build();
    expect(() => parseReplayManifest({ ...manifest, format: 'x' })).toThrow(/format/);
    const m = parseReplayManifest(manifest);
    expect(() => decodeReplay(m, buf.slice(0, 10))).toThrow(/bytes/);
    expect(() => decodeReplay({ ...m, sections: m.sections.slice(1) }, buf)).toThrow(/poses/);
    // The second keyframe claims two LiDAR points where only one is left.
    const bad = buf.slice(0);
    new DataView(bad).setUint32(32 + 32 + 20, 2, true);
    expect(() => decodeReplay(m, bad)).toThrow(/batch/);
  });

  it('interpolates the pose between scans', () => {
    const { manifest, buf } = build();
    const d = decodeReplay(parseReplayManifest(manifest), buf);
    const out: [number, number, number] = [0, 0, 0];
    poseAt(d.poses, 0.5, out);
    expect(out[0]).toBeCloseTo(0.15, 6);
    expect(out[2]).toBeCloseTo(0.25, 6);
    poseAt(d.poses, 5, out);
    expect(out[0]).toBeCloseTo(0.3, 6);
  });

  it('decodes the mesh file and refuses a wrong size', () => {
    const mesh = decodeMesh(meshFile());
    expect(mesh.positions.length).toBe(12);
    expect(mesh.positions[8]).toBeCloseTo(0.5, 3);
    expect(Array.from(mesh.firstSeen)).toEqual([0, 1.2000000476837158, Infinity, 3]);
    expect(Array.from(mesh.index)).toEqual([0, 1, 2, 1, 3, 2]);
    expect(() => decodeMesh(meshFile().slice(0, 20))).toThrow(/bytes/);
  });

  it("decodes a site map's occupancy as all seen, the same grid shape as the replay's", () => {
    const g = decodeOccupancy({ origin: [-1, -1], res: 0.04, w: 3, h: 2, cells: 'u2,f3,o1' });
    expect(Array.from(g.state)).toEqual([0, 0, 1, 1, 1, 2]);
    expect(Array.from(g.time)).toEqual([Infinity, Infinity, 0, 0, 0, 0]);
    expect(() =>
      decodeOccupancy({ origin: [0, 0], res: 0.04, w: 3, h: 2, cells: 'u2,f3' }),
    ).toThrow(/5 of 6/);
    expect(() => decodeOccupancy({ origin: [0, 0], res: 0.04, w: 1, h: 1, cells: 'x1' })).toThrow(
      /bad run/,
    );
    const { manifest, buf } = build();
    const r = replayGrid(decodeReplay(parseReplayManifest(manifest), buf));
    expect([r.w, r.h, r.res, Array.from(r.state)]).toEqual([2, 2, 0.04, [1, 2, 0, 1]]);
  });

  it('frames the known cells, not the unknown margin', () => {
    // 4 × 3 cells of 0.5 m from (-1, 2); known: x 1..2 of row 1, x 2 of row 2.
    const g = decodeOccupancy({ origin: [-1, 2], res: 0.5, w: 4, h: 3, cells: 'u5,f1,o1,u3,f1,u1' });
    const c = knownCorners(g, 1.6);
    expect(c).toHaveLength(8);
    expect(c.slice(0, 4)).toEqual([
      [-0.5, 2.5, 0],
      [0.5, 2.5, 0],
      [0.5, 3.5, 0],
      [-0.5, 3.5, 0],
    ]);
    expect(c.slice(4).map((p) => p[2])).toEqual([1.6, 1.6, 1.6, 1.6]);
    // Nothing known yet: the whole grid.
    const none = knownCorners(decodeOccupancy({ origin: [-1, 2], res: 0.5, w: 4, h: 3, cells: 'u12' }), 1);
    expect([none[0], none[2]]).toEqual([
      [-1, 2, 0],
      [1, 3.5, 0],
    ]);
  });
});
