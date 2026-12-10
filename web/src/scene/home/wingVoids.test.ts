import { describe, expect, it } from 'vitest';
import type { Layout, Room, Wall } from '@/data/contract';
import { classifyWall } from '@/scene/apartment/wallGeometry';
import { parseWing } from '@/data/home/parseWing';
import { pointInPolygon } from '@/lib/geometry2d';
import { jsonAsset } from '@/test/fixtures';
import { enclosedVoids, withEnclosedVoids } from './wingVoids';
import wingNightUrl from '../../../public/recordings/wing_night.json.gz?inline';

const wingNight: unknown = await jsonAsset(wingNightUrl);

const room = (id: string, x0: number, y0: number, x1: number, y1: number): Room => ({
  id,
  name: id,
  kind: 'Living',
  floor: 'Oak',
  polygon: [
    [x0, y0],
    [x1, y0],
    [x1, y1],
    [x0, y1],
  ],
});

const wall = (id: string, a: [number, number], b: [number, number]): Wall => ({
  id,
  a,
  b,
  thicknessM: 0.12,
  heightM: 2.4,
});

// Two 4 × 4 units with a 0.2 m gap between them, a 1 × 1 closed corner in
// the first, all inside one outer wall.
const rooms = [room('a', 0, 0, 3, 4), room('a2', 3, 0, 4, 3), room('b', 0, 4.2, 4, 8.2)];
const walls = [
  wall('outer-s', [0, 0], [4, 0]),
  wall('outer-e', [4, 0], [4, 8.2]),
  wall('outer-n', [4, 8.2], [0, 8.2]),
  wall('outer-w', [0, 8.2], [0, 0]),
  wall('a-n', [0, 4], [4, 4]),
  wall('b-s', [0, 4.2], [4, 4.2]),
  wall('corner-w', [3, 3], [3, 4]),
  wall('corner-s', [3, 3], [4, 3]),
];
const area = (v: readonly (readonly [readonly [number, number], readonly [number, number]])[]) =>
  v.reduce((s, [a, b]) => s + (b[0] - a[0]) * (b[1] - a[1]), 0);

describe('enclosedVoids', () => {
  const voids = enclosedVoids(rooms, walls);

  it('finds the closed corner and the gap between the units, not the outside', () => {
    const inside = (x: number, y: number) =>
      voids.some(([a, b]) => x >= a[0] && x <= b[0] && y >= a[1] && y <= b[1]);
    expect(inside(3.5, 3.5)).toBe(true);
    expect(inside(2, 4.1)).toBe(true);
    expect(inside(-0.2, 2)).toBe(false);
    expect(inside(2, 9)).toBe(false);
    // Nothing near the rooms' own area: the corner is about 1 m², the gap a thin strip.
    expect(area(voids)).toBeLessThan(1.5);
  });

  it('is empty for a layout whose rooms fill the walls', () => {
    expect(
      enclosedVoids(
        [room('r', 0, 0, 2, 2)],
        [
          wall('s', [0, 0], [2, 0]),
          wall('e', [2, 0], [2, 2]),
          wall('n', [2, 2], [0, 2]),
          wall('w', [0, 2], [0, 0]),
        ],
      ),
    ).toEqual([]);
  });
});

describe('withEnclosedVoids', () => {
  it('turns the walls between the units into interior walls, outer walls stay exterior', () => {
    const layout = { rooms, walls, openings: [], furniture: [], zones: [] } as unknown as Layout;
    const before = classifyWall(walls[4] as Wall, rooms);
    const drawn = withEnclosedVoids(layout);
    const after = classifyWall(walls[4] as Wall, drawn.rooms);
    expect(before.kind).toBe('exterior');
    expect(after.kind).toBe('interior');
    expect(classifyWall(walls[0] as Wall, drawn.rooms).kind).toBe('exterior');
    expect(drawn.rooms.filter((r) => r.id.startsWith('void-')).every((r) => r.name === '')).toBe(
      true,
    );
  });
});

describe('the wing written by vigil-wing', () => {
  const wing = parseWing(wingNight);
  const voids = enclosedVoids(wing.layout.rooms, wing.layout.walls);
  const inVoid = (p: [number, number]) =>
    voids.some(([a, b]) => p[0] >= a[0] && p[0] <= b[0] && p[1] >= a[1] && p[1] <= b[1]);

  it("fills every apartment's closed service corner (no black hole next to the door)", () => {
    for (const apt of wing.apartments) {
      // The standard apartment leaves its notch to no room (local x 7.12–8.5, y 2.2–4.72; this point lies in it in recordings of either layout).
      const c = Math.cos(apt.yawRad);
      const s = Math.sin(apt.yawRad);
      const local: [number, number] = [7.6, 3.1];
      const p: [number, number] = [
        apt.origin[0] + c * local[0] - s * local[1],
        apt.origin[1] + s * local[0] + c * local[1],
      ];
      expect(inVoid(p)).toBe(true);
    }
  });

  it('leaves only the outer walls exterior (party walls cut like interior walls)', () => {
    const drawn = withEnclosedVoids(wing.layout);
    const exterior = wing.layout.walls.filter((w) => classifyWall(w, drawn.rooms).kind === 'exterior');
    const onOutline = (w: Wall) => {
      const xs = [w.a[0], w.b[0]];
      const ys = [w.a[1], w.b[1]];
      const onX = (v: number) => xs.every((x) => Math.abs(x - v) < 0.05);
      const onY = (v: number) => ys.every((y) => Math.abs(y - v) < 0.05);
      // The building's outline: the north wall n-north is at y = 27.48 since b64c404d
      // (fixtures/wing/layout.json:2595).
      return onX(0) || onX(19.4) || onY(-6) || onY(27.48);
    };
    expect(exterior.filter((w) => !onOutline(w)).map((w) => w.id)).toEqual([]);
  });

  it('adds no floor inside a room or outside the building', () => {
    const rooms = wing.layout.rooms;
    for (const [a, b] of voids) {
      const mid: [number, number] = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
      expect(rooms.some((r) => pointInPolygon(mid, r.polygon))).toBe(false);
    }
    // 8 corners of 3.2 m² plus thin gaps between apartments, not whole rooms.
    expect(area(voids)).toBeLessThan(45);
  });
});
