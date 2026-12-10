import { describe, expect, it } from 'vitest';
import type { Opening, Room, Wall } from '@/data/contract';
import {
  classifyWall,
  clipPiece,
  cutHeight,
  pieceBox,
  wallFrame,
  wallPieces,
  type WallClass,
} from './wallGeometry';

const wall = (id: string, a: [number, number], b: [number, number]): Wall => ({
  id,
  a,
  b,
  thicknessM: 0.12,
  heightM: 2.4,
});

const opening = (over: Partial<Opening>): Opening => ({
  id: 'o',
  wallId: 'w',
  kind: 'Door',
  offsetM: 1,
  widthM: 0.9,
  sillM: 0,
  heightM: 2.05,
  ...over,
});

/** A bedroom with a bathroom to the north-east, like the recorded apartment. */
const rooms: Room[] = [
  {
    id: 'bed',
    name: 'Bedroom',
    kind: 'Bedroom',
    floor: 'Oak',
    polygon: [
      [0, 0],
      [4.5, 0],
      [4.5, 4.72],
      [0, 4.72],
    ],
  },
  {
    id: 'bath',
    name: 'Bath',
    kind: 'Bathroom',
    floor: 'Tile',
    polygon: [
      [4.5, 2.2],
      [7.12, 2.2],
      [7.12, 4.72],
      [4.5, 4.72],
    ],
  },
];

describe('wallFrame', () => {
  it('gives direction, left normal, length and heading', () => {
    const f = wallFrame(wall('w', [0, 0], [0, 3]));
    expect(f.length).toBe(3);
    expect(f.dir).toEqual([0, 1]);
    expect(f.normal).toEqual([-1, 0]);
    expect(f.angle).toBeCloseTo(Math.PI / 2);
  });
});

describe('wallPieces', () => {
  it('is one full-height piece without openings, extended by half the thickness', () => {
    expect(wallPieces(wall('w', [0, 0], [4, 0]), [])).toEqual([
      { u0: -0.06, u1: 4.06, z0: 0, z1: 2.4, kind: 'solid' },
    ]);
  });

  it('leaves a lintel over a door and a sill + lintel around a window', () => {
    const pieces = wallPieces(wall('w', [0, 0], [6, 0]), [
      opening({ offsetM: 1, widthM: 0.9 }),
      opening({ id: 'win', kind: 'Window', offsetM: 3, widthM: 1.4, sillM: 0.8, heightM: 1.3 }),
    ]);
    const kinds = pieces.map(
      (p) => `${p.kind}:${p.u0.toFixed(2)}-${p.u1.toFixed(2)}@${p.z0}-${p.z1}`,
    );
    expect(kinds).toEqual([
      'solid:-0.06-1.00@0-2.4',
      'lintel:1.00-1.90@2.05-2.4',
      'solid:1.90-3.00@0-2.4',
      'sill:3.00-4.40@0-0.8',
      'lintel:3.00-4.40@2.1-2.4',
      'solid:4.40-6.06@0-2.4',
    ]);
  });

  it('ignores openings on other walls and clamps ones running past the end', () => {
    const pieces = wallPieces(wall('w', [0, 0], [2, 0]), [
      opening({ wallId: 'other' }),
      opening({ offsetM: 1.5, widthM: 2 }),
    ]);
    expect(pieces.map((p) => p.kind)).toEqual(['solid', 'lintel', 'solid']);
    expect(pieces[1]?.u1).toBe(2);
  });
});

describe('clipPiece and pieceBox', () => {
  it('cuts a piece to a height and drops what is entirely above it', () => {
    const piece = { u0: 0, u1: 1, z0: 2.05, z1: 2.4, kind: 'lintel' as const };
    expect(clipPiece(piece, 1)).toBeNull();
    expect(clipPiece({ ...piece, z0: 0 }, 1)?.z1).toBe(1);
  });

  it('places the piece box in the world', () => {
    const box = pieceBox(wall('w', [1, 1], [1, 5]), { u0: 0, u1: 2, z0: 0, z1: 1, kind: 'solid' });
    expect(box.center).toEqual([1, 2, 0.5]);
    expect(box.size).toEqual([2, 0.12, 1]);
    expect(box.yaw).toBeCloseTo(Math.PI / 2);
  });
});

describe('classifyWall', () => {
  it('finds exterior walls and their outward side', () => {
    const south = classifyWall(wall('s', [0, 0], [4.5, 0]), rooms) as Extract<
      WallClass,
      { kind: 'exterior' }
    >;
    expect(south.kind).toBe('exterior');
    expect(Math.abs(south.outward[0])).toBe(0);
    expect(south.outward[1]).toBe(-1);
    const west = classifyWall(wall('w', [0, 4.72], [0, 0]), rooms) as Extract<
      WallClass,
      { kind: 'exterior' }
    >;
    expect(west.kind).toBe('exterior');
    expect(west.outward[0]).toBeCloseTo(-1);
    expect(classifyWall(wall('n', [7.12, 4.72], [0, 4.72]), rooms).kind).toBe('exterior');
  });

  it('treats walls between rooms as interior', () => {
    expect(classifyWall(wall('e', [4.5, 2.2], [4.5, 4.72]), rooms)).toEqual({ kind: 'interior' });
  });
});

describe('cutHeight', () => {
  const south = wall('s', [0, 0], [4.5, 0]);
  const cls = classifyWall(south, rooms);

  it('lowers exterior walls that face the camera and keeps back walls full height', () => {
    expect(cutHeight(south, cls, [0, -1])).toBeCloseTo(0.22);
    expect(cutHeight(south, cls, [0.7, 0.7])).toBe(2.4);
  });

  it('cuts interior walls to the interior height', () => {
    expect(cutHeight(south, { kind: 'interior' }, [0, -1])).toBeCloseTo(0.9);
  });
});
