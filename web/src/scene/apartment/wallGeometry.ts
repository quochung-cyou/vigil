/**
 * Pure wall geometry for the cutaway model: a wall's local frame, the solid
 * pieces left after cutting doors and windows, which walls are exterior (and
 * which way they face), and how far each wall is cut down for the camera.
 *
 * Along-wall coordinate u runs from the wall's `a` end (0) to `b` (length);
 * heights z are metres above the floor. Results are world-frame.
 */
import type { Opening, Room, Wall } from '@/data/contract';
import { add2, dot2, length2, pointInPolygon, scale2, sub2 } from '@/lib/geometry2d';
import type { Vec2, Vec3 } from '@/lib/vec';

export interface WallFrame {
  readonly start: Vec2;
  /** Unit vector from a to b. */
  readonly dir: Vec2;
  /** Unit normal to the left of a→b. */
  readonly normal: Vec2;
  readonly length: number;
  /** Heading of a→b, radians. */
  readonly angle: number;
}

export function wallFrame(wall: Wall): WallFrame {
  const d = sub2(wall.b, wall.a);
  const length = length2(d);
  const dir: Vec2 = length > 0 ? [d[0] / length, d[1] / length] : [1, 0];
  return {
    start: wall.a,
    dir,
    normal: [-dir[1], dir[0]],
    length,
    angle: Math.atan2(dir[1], dir[0]),
  };
}

export type PieceKind = 'solid' | 'sill' | 'lintel';

export interface WallPiece {
  readonly u0: number;
  readonly u1: number;
  readonly z0: number;
  readonly z1: number;
  readonly kind: PieceKind;
}

const MIN_SIZE = 1e-3;

/**
 * Solid pieces of a wall after cutting its openings. Walls are extended by
 * half their thickness at both ends so corners close.
 */
export function wallPieces(wall: Wall, openings: readonly Opening[]): WallPiece[] {
  const { length } = wallFrame(wall);
  const ext = wall.thicknessM / 2;
  const H = wall.heightM;
  const holes = openings
    .filter((o) => o.wallId === wall.id)
    .map((o) => ({ o, u0: Math.max(0, o.offsetM), u1: Math.min(length, o.offsetM + o.widthM) }))
    .filter((h) => h.u1 - h.u0 > MIN_SIZE)
    .sort((x, y) => x.u0 - y.u0);

  const pieces: WallPiece[] = [];
  let cursor = -ext;
  for (const { o, u0, u1 } of holes) {
    if (u0 - cursor > MIN_SIZE) pieces.push({ u0: cursor, u1: u0, z0: 0, z1: H, kind: 'solid' });
    const top = Math.min(H, o.sillM + o.heightM);
    if (o.sillM > MIN_SIZE) pieces.push({ u0, u1, z0: 0, z1: Math.min(H, o.sillM), kind: 'sill' });
    if (H - top > MIN_SIZE) pieces.push({ u0, u1, z0: top, z1: H, kind: 'lintel' });
    cursor = Math.max(cursor, u1);
  }
  if (length + ext - cursor > MIN_SIZE) {
    pieces.push({ u0: cursor, u1: length + ext, z0: 0, z1: H, kind: 'solid' });
  }
  return pieces;
}

/** Cut a piece down to `cutZ`; null when nothing of it remains. */
export function clipPiece(piece: WallPiece, cutZ: number): WallPiece | null {
  const z1 = Math.min(piece.z1, cutZ);
  return z1 - piece.z0 > MIN_SIZE ? { ...piece, z1 } : null;
}

export interface PieceBox {
  /** Box centre, world frame. */
  readonly center: Vec3;
  /** [along the wall, across (thickness), height]. */
  readonly size: Vec3;
  /** Heading of the wall (rotation about z). */
  readonly yaw: number;
}

export function pieceBox(wall: Wall, piece: WallPiece): PieceBox {
  const f = wallFrame(wall);
  const mid = add2(f.start, scale2(f.dir, (piece.u0 + piece.u1) / 2));
  return {
    center: [mid[0], mid[1], (piece.z0 + piece.z1) / 2],
    size: [piece.u1 - piece.u0, wall.thicknessM, piece.z1 - piece.z0],
    yaw: f.angle,
  };
}

export type WallClass = { kind: 'exterior'; outward: Vec2 } | { kind: 'interior' };

/**
 * A wall with a room on one side only is exterior; its outward normal points
 * to the empty side. Walls between rooms (or free-standing) are interior.
 */
export function classifyWall(wall: Wall, rooms: readonly Room[]): WallClass {
  const f = wallFrame(wall);
  const mid = add2(f.start, scale2(f.dir, f.length / 2));
  const probe = wall.thicknessM / 2 + 0.05;
  const inside = (p: Vec2) => rooms.some((r) => pointInPolygon(p, r.polygon));
  const left = inside(add2(mid, scale2(f.normal, probe)));
  const right = inside(sub2(mid, scale2(f.normal, probe)));
  if (left && !right) return { kind: 'exterior', outward: scale2(f.normal, -1) };
  if (right && !left) return { kind: 'exterior', outward: f.normal };
  return { kind: 'interior' };
}

export interface CutawayHeights {
  /** Exterior walls between the camera and the interior. */
  front: number;
  /** Walls between rooms. */
  interior: number;
}

export const DEFAULT_CUTAWAY: CutawayHeights = { front: 0.22, interior: 0.9 };

/**
 * How tall a wall is drawn for a camera whose horizontal direction (from the
 * model toward the camera) is `toCamera`. Back walls keep their full height.
 */
export function cutHeight(
  wall: Wall,
  cls: WallClass,
  toCamera: Vec2,
  heights: CutawayHeights = DEFAULT_CUTAWAY,
): number {
  if (cls.kind === 'interior') return Math.min(wall.heightM, heights.interior);
  return dot2(cls.outward, toCamera) > 0.2 ? Math.min(wall.heightM, heights.front) : wall.heightM;
}
