import { describe, expect, it } from 'vitest';
import type { MappedDoor, SiteMap, Wall } from '@/data/contract';
import type { Vec3 } from '@/lib/vec';
import {
  cellOutline,
  coverageVolume,
  firstHit,
  footprint,
  inField,
  inTheWay,
  occludersOf,
  surfaceCells,
  type Field,
} from './coverage';
import { cross, imageBasis, norm } from './frustumGeometry';

const wall = (id: string, a: [number, number], b: [number, number], heightM = 2.5): Wall => ({
  id,
  a,
  b,
  thicknessM: 0.1,
  heightM,
});

const door = (wallId: string, state: 'Open' | 'Closed'): MappedDoor => ({
  opening: { id: `d-${wallId}`, wallId, kind: 'Door', offsetM: 1, widthM: 1, sillM: 0, heightM: 2 },
  state,
  centre: [1.5, 0],
  connects: [],
  heightMeasured: false,
});

const piece = (id: string, position: [number, number], sizeM: [number, number, number]) => ({
  item: { id, kind: 'Wardrobe', position, yawRad: 0, sizeM, movable: false },
  roomId: null,
  kindScore: 1,
  alternative: null,
  heightMeasured: true,
});

/**
 * A 4 m × 4 m room seen free everywhere, walled round to `heightM` under a
 * ceiling the robot measured there, with a wardrobe near the camera's corner
 * and a bed beyond it.
 */
function room(doors: MappedDoor[] = [], heightM = 2.5): SiteMap {
  return {
    occupancy: { origin: [0, 0], res: 0.1, w: 40, h: 40, cells: 'f1600' },
    ceilingHeightM: heightM,
    walls: [
      wall('s', [0, 0], [4, 0], heightM),
      wall('e', [4, 0], [4, 4], heightM),
      wall('n', [4, 4], [0, 4], heightM),
      wall('w', [0, 4], [0, 0], heightM),
    ],
    doors,
    furniture: [
      piece('wardrobe', [1.6, 1.6], [0.6, 0.6, 2.0]),
      piece('bed', [3.0, 2.0], [2.0, 1.6, 0.5]),
    ],
  } as unknown as SiteMap;
}

const CAMERA: Field = { kind: 'Frustum', hFovDeg: 102, vFovDeg: 67, rangeM: 6 };
const MOUNT: Vec3 = [0.2, 0.2, 2.4];

/** An image frame looking into the room from the corner, rows level (vigil-hw's camera_basis rule). */
function cornerBasis() {
  const axis = norm([1, 1, -1.2]);
  const right = norm(cross(axis, [0, 0, 1]));
  const down = cross(axis, right);
  return imageBasis(axis, right, down);
}

describe('occluders from the robot map', () => {
  it('cut a doorway the robot saw open, keep the wall above it, and keep a closed door solid', () => {
    const open = occludersOf(room([door('s', 'Open')])).walls;
    const south = open.filter((p) => Math.abs(p.centre[1]) < 1e-9);
    expect(south.map((p) => [p.centre[0], p.bottom, p.top])).toEqual([
      [0.5, 0, 2.5],
      [1.5, 2, 2.5],
      [3, 0, 2.5],
    ]);
    const closed = occludersOf(room([door('s', 'Closed')])).walls.filter(
      (p) => Math.abs(p.centre[1]) < 1e-9,
    );
    expect(closed).toHaveLength(1);
  });

  it('stop a ray at the floor, at a wall face, or at the range', () => {
    const occ = occludersOf(room());
    const all = [...occ.walls, ...occ.furniture];
    expect(firstHit([1, 1, 1], [0, 0, -1], 5, all, occ.ceilingM)).toBeCloseTo(1, 9);
    expect(firstHit([3, 3, 1], [1, 0, 0], 5, all, occ.ceilingM)).toBeCloseTo(0.95, 9);
    expect(firstHit([3, 3, 1], [1, 0, 0], 0.5, all, occ.ceilingM)).toBe(0.5);
  });
});

describe('a sensor field', () => {
  it('is a frustum of its h × v angles, or a cone of its half-angle', () => {
    const b = cornerBasis();
    expect(inField(b, CAMERA, b.forward)).toBe(true);
    const wide: Vec3 = norm([
      b.forward[0] + b.right[0] * 1.1,
      b.forward[1] + b.right[1] * 1.1,
      b.forward[2] + b.right[2] * 1.1,
    ]);
    expect(inField(b, CAMERA, wide)).toBe(true); // 47.7° off the axis, inside ±51°
    expect(inField(b, { ...CAMERA, kind: 'Cone', hFovDeg: 14.5 }, wide)).toBe(false);
    expect(inField(b, CAMERA, [-b.forward[0], -b.forward[1], -b.forward[2]])).toBe(false);
  });

  it('takes the registered roll, not one derived from the axis', () => {
    const b = cornerBasis();
    const rolled = imageBasis(b.forward, [-b.up[0], -b.up[1], -b.up[2]], b.right);
    expect(rolled.right).toEqual(norm([-b.up[0], -b.up[1], -b.up[2]]));
  });
});

describe('coverage on the map', () => {
  const map = room();
  const occ = occludersOf(map);
  const { cells, step } = surfaceCells(map, occ);
  const { seen, hidden } = footprint(MOUNT, cornerBasis(), CAMERA, occ, cells);
  const at = (list: typeof cells, x: number, y: number) =>
    list.find((c) => Math.abs(c.x - x) < step / 2 && Math.abs(c.y - y) < step / 2);

  it('surfaces are the floor, and the furniture tops where a piece stands', () => {
    expect(step).toBeCloseTo(0.1, 9);
    expect(at(cells, 0.85, 0.85)?.z).toBe(0);
    expect(at(cells, 2.65, 2.65)?.z).toBe(0.5);
    expect(at(cells, 1.65, 1.65)?.z).toBe(2.0);
  });

  it('reads the bed corner behind the wardrobe as hidden, never as covered', () => {
    expect(at(hidden, 2.65, 2.65)).toBeDefined();
    expect(at(seen, 2.65, 2.65)).toBeUndefined();
    // The bed's other end, clear of the wardrobe, is seen; so is the floor in front of the wardrobe.
    expect(at(seen, 3.75, 1.35)).toBeDefined();
    expect(at(seen, 0.85, 0.85)).toBeDefined();
  });

  it('counts nothing beyond its range', () => {
    const near = footprint(MOUNT, cornerBasis(), { ...CAMERA, rangeM: 2 }, occ, cells);
    expect(near.seen.length + near.hidden.length).toBeLessThan(seen.length + hidden.length);
    for (const c of [...near.seen, ...near.hidden]) {
      expect(Math.hypot(c.x - MOUNT[0], c.y - MOUNT[1], c.z - MOUNT[2])).toBeLessThanOrEqual(
        2 + 1e-9,
      );
    }
  });

  it('has a volume cut where its rays meet the room, scaled 0..1 along the axis', () => {
    const v = coverageVolume(MOUNT, cornerBasis(), CAMERA, occ, 8);
    expect(v).not.toBeNull();
    const p = v?.positions ?? new Float32Array();
    expect(p.length % 9).toBe(0);
    expect(p.every((x) => Number.isFinite(x))).toBe(true);
    let maxAlong = -Infinity;
    for (let i = 1; i < p.length; i += 3) maxAlong = Math.max(maxAlong, p[i] ?? 0);
    expect(maxAlong).toBeCloseTo(1, 5);
    // The field stops in the room: nothing reaches past the far walls (4.2 m away along the diagonal at most).
    expect((v?.length ?? 0) < 6).toBe(true);
    expect(coverageVolume(MOUNT, cornerBasis(), { ...CAMERA, kind: 'Plane' }, occ)).toBeNull();
  });

  it('outlines what it sees: each cell side with no seen cell beside it', () => {
    const block = [
      { x: 0.05, y: 0.05, z: 0 },
      { x: 0.15, y: 0.05, z: 0 },
      { x: 0.05, y: 0.15, z: 0 },
      { x: 0.15, y: 0.15, z: 0 },
    ];
    expect(cellOutline(block, 0.1)).toHaveLength(8 * 6);
    expect(cellOutline([], 0.1)).toEqual([]);
  });
});

describe('a unit as the robot measured its room', () => {
  // The robot's walls are a few centimetres off and its ceiling lower than the unit:
  // the unit lands inside the footprint of the wall it hangs on, above that wall's top.
  const low = room([], 2.18);
  const occ = occludersOf(low);
  // On the south wall, 0.6 m from the west one, looking diagonally into the room (as the lab map's unit).
  const mount: Vec3 = [0.6, 0.009, 2.36];
  const axis = norm([1, 1, -1.2]);
  const right = norm(cross(axis, [0, 0, 1]));
  const b = imageBasis(axis, right, cross(axis, right));

  it('is not hidden by the wall it is mounted on, which is kept behind it', () => {
    const { prisms } = inTheWay(mount, b.forward, occ);
    expect(prisms.filter((p) => p.top > 0 && p.half[1] === 0.05)).toHaveLength(3);
    // The south wall, cut back to just behind the unit: from its far face (y = -0.05) to y ≈ 0.004.
    const south = prisms.find((p) => Math.abs(p.centre[0] - 2) < 1e-9 && p.half[1] < 0.05);
    expect(south).toBeDefined();
    expect((south?.centre[1] ?? 0) + (south?.half[1] ?? 0)).toBeCloseTo(0.004, 6);
    expect((south?.centre[1] ?? 0) - (south?.half[1] ?? 0)).toBeCloseTo(-0.05, 6);
    // Nothing but a wall can hide the floor near the south wall (the furniture stands further in).
    const { cells } = surfaceCells(low, occ);
    const { seen, hidden } = footprint(mount, b, CAMERA, occ, cells);
    const nearWall = (list: typeof cells) => list.filter((c) => c.y < 1.0 && c.z === 0).length;
    expect(nearWall(hidden)).toBe(0);
    expect(nearWall(seen)).toBeGreaterThan(0);
  });

  it('hangs below its ceiling: no ray passes over the walls into the next room', () => {
    const { prisms, ceilingM } = inTheWay(mount, b.forward, occ);
    expect(ceilingM).toBe(2.36);
    // Nearly level toward the east wall (face at x = 3.95): stopped there, not 6 m out.
    const d = norm([1, 0, -0.01]);
    expect(firstHit([2.0, 2.0, 2.36], d, 6, prisms, ceilingM)).toBeLessThan(2.0);
    // Straight up from the ceiling: nowhere to go.
    expect(firstHit(mount, [0, 0, 1], 6, prisms, ceilingM)).toBe(0);
  });

  it('in a corner, inside both walls, sees nothing beyond them', () => {
    // The lab map's case: the unit lands within the footprints of both corner walls (faces at -0.05).
    const corner: Vec3 = [0.02, 0.03, 2.36];
    const { prisms, ceilingM } = inTheWay(corner, b.forward, occ);
    // A near-level ray back along the west wall meets it within centimetres, not 6 m out of the room.
    expect(firstHit(corner, norm([-0.2, 1, -0.02]), 6, prisms, ceilingM)).toBeLessThan(0.3);
    const v = coverageVolume(corner, b, CAMERA, occ, 16);
    const p = v?.positions ?? new Float32Array();
    const len = v?.length ?? 0;
    let outside = 0;
    for (let i = 0; i + 2 < p.length; i += 3) {
      const [lx, ly, lz] = [p[i] ?? 0, p[i + 1] ?? 0, p[i + 2] ?? 0];
      const world = [0, 1, 2].map(
        (k) =>
          (corner[k] ?? 0) +
          len * (lx * (b.right[k] ?? 0) + ly * (b.forward[k] ?? 0) + lz * (b.up[k] ?? 0)),
      );
      if ((world[0] ?? 0) < -0.051 || (world[1] ?? 0) < -0.051) outside++;
    }
    expect(p.length).toBeGreaterThan(0);
    expect(outside).toBe(0);
  });
});
