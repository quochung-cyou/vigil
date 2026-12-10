/**
 * Which way a piece of furniture faces. The contract gives a footprint and a
 * yaw but not which side is the front, and recordings are not consistent
 * about it (a sink faces local −y, a toilet local +y). So the front is
 * inferred from the room: the back goes against the nearest wall, chairs
 * face their table, free-standing seats face the room. Movable aids follow
 * the heading convention (front = local +x), as the simulator moves them.
 *
 * Models are built in a canonical frame: x across, y front→back with the
 * FRONT at −y, z up.
 */
import type { Furniture, FurnitureKind, Layout } from '@/data/contract';
import {
  centroid,
  distanceToSegment,
  dot2,
  normalize2,
  pointInPolygon,
  rotate2,
  sub2,
} from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';

/**
 * What the inference reads of a space: its walls, its furniture (chairs face
 * their table) and its room outlines. A Layout, or a robot's SiteMap.
 */
export type OrientationSpace = Pick<Layout, 'walls' | 'furniture'> & {
  rooms: readonly { polygon: Vec2[] }[];
};

export type FrontRule = 'long' | 'short' | 'any' | 'heading' | 'none';

export const FRONT_RULE: Record<FurnitureKind, FrontRule> = {
  Bed: 'long',
  Nightstand: 'any',
  Armchair: 'any',
  Wheelchair: 'long',
  Walker: 'heading',
  Wardrobe: 'short',
  Table: 'none',
  DiningChair: 'any',
  Sofa: 'short',
  Toilet: 'long',
  Sink: 'short',
  Plant: 'none',
  FloorLamp: 'none',
  RobotDock: 'short',
};

/** A side this close to a wall (metres, from the wall face) counts as "against the wall". */
export const AGAINST_WALL_M = 0.35;
/** Chairs within this distance of a table face it. */
export const TABLE_REACH_M = 1.3;

export interface Orientation {
  /** Front direction in the item's local frame (one of ±x, ±y). */
  readonly front: Vec2;
  /** Extent across the front and front-to-back, metres. */
  readonly width: number;
  readonly depth: number;
  readonly height: number;
  /** Rotation from the canonical frame (front at −y) to the item's local frame. */
  readonly canonicalYaw: number;
}

const AXES: readonly Vec2[] = [
  [1, 0],
  [-1, 0],
  [0, 1],
  [0, -1],
];

/** The orientation of an item whose front is known (`front`: one of ±x, ±y in its local frame). */
export function orientation(item: Furniture, front: Vec2): Orientation {
  const alongX = front[1] === 0;
  const [sx, sy, sz] = item.sizeM;
  return {
    front,
    width: alongX ? sy : sx,
    depth: alongX ? sx : sy,
    height: sz,
    canonicalYaw: Math.atan2(front[1], front[0]) + Math.PI / 2,
  };
}

function candidates(item: Furniture, rule: FrontRule): Vec2[] {
  const [sx, sy] = item.sizeM;
  if (rule === 'any' || sx === sy) return [...AXES];
  const longIsX = sx > sy;
  const alongX = rule === 'long' ? longIsX : !longIsX;
  return AXES.filter((a) => (alongX ? a[1] === 0 : a[0] === 0));
}

/** The wall nearest the item's side opposite `front`, and the gap to its face. */
export function nearestBackWall(
  item: Furniture,
  front: Vec2,
  layout: OrientationSpace,
): { wallId: string; gap: number } | null {
  const world = rotate2(front, item.yawRad);
  const half = (front[1] === 0 ? item.sizeM[0] : item.sizeM[1]) / 2;
  const back: Vec2 = [item.position[0] - world[0] * half, item.position[1] - world[1] * half];
  let best: { wallId: string; gap: number } | null = null;
  for (const wall of layout.walls) {
    const gap = distanceToSegment(back, wall.a, wall.b) - wall.thicknessM / 2;
    if (!best || gap < best.gap) best = { wallId: wall.id, gap };
  }
  return best;
}

function backGap(item: Furniture, front: Vec2, layout: OrientationSpace): number {
  return nearestBackWall(item, front, layout)?.gap ?? Infinity;
}

function bestAligned(item: Furniture, options: readonly Vec2[], toward: Vec2): Vec2 {
  const dir = normalize2(sub2(toward, item.position));
  let best = options[0] ?? AXES[0] ?? [1, 0];
  let score = -Infinity;
  for (const a of options) {
    const s = dot2(rotate2(a, item.yawRad), dir);
    if (s > score) {
      best = a;
      score = s;
    }
  }
  return best;
}

export function inferOrientation(item: Furniture, layout: OrientationSpace): Orientation {
  const rule = FRONT_RULE[item.kind];
  if (rule === 'heading' || rule === 'none') return orientation(item, [1, 0]);
  const options = candidates(item, rule);

  if (item.kind === 'DiningChair' || item.kind === 'Armchair') {
    const table = layout.furniture.find(
      (f) =>
        f.kind === 'Table' &&
        Math.hypot(f.position[0] - item.position[0], f.position[1] - item.position[1]) <
          TABLE_REACH_M,
    );
    if (table) return orientation(item, bestAligned(item, options, table.position));
  }

  const gaps = options
    .map((a) => ({ a, gap: backGap(item, a, layout) }))
    .sort((x, y) => x.gap - y.gap);
  const nearest = gaps[0];
  if (nearest && nearest.gap < AGAINST_WALL_M) return orientation(item, nearest.a);

  const room = layout.rooms.find((r) => pointInPolygon(item.position, r.polygon));
  const center = room ? centroid(room.polygon) : item.position;
  return orientation(item, bestAligned(item, options, center));
}
