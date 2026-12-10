/**
 * Where a hinged door's leaf is at an opening angle: the website's port of
 * the one geometry, `vigil_contract::door` (code/crates/vigil-contract/src/door.rs,
 * `leaf_frame` and `LeafFrame::at`), step for step. doorLeaf.test.ts holds the
 * two equal on the cases the Rust writes (`contract/generated/doorLeafCases.json`).
 *
 * The leaf is a box the opening's width long, its height high and
 * `thicknessM` thick. It turns about a vertical axis at its hinge jamb, on
 * the wall face of the room it swings into: closed (0) it fills the
 * opening flush with that face; at π/2 it stands square to the wall in
 * that room.
 */
import type { DoorFrame, Layout } from '@/data/contract';
import { pointInPolygon } from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';

/** A leaf at one angle: [length, thickness, height], local x turned `yawRad` from world x. */
export interface LeafBox {
  centre: Vec2;
  zM: [number, number];
  sizeM: [number, number, number];
  yawRad: number;
  /** The hinge axis on the floor plan, the same at every angle. */
  hinge: Vec2;
}

/**
 * The leaf of opening `openingId` where a frame's `doors` put it (an
 * apartment's episode frame, or the wing overview's frame by the wing
 * layout's ids), or null when the frame gives no angle for it.
 */
export function leafFromDoors(
  layout: Layout,
  openingId: string,
  doors: readonly DoorFrame[] | undefined,
): LeafBox | null {
  const door = doors?.find((d) => d.id === openingId);
  return door ? leafBox(layout, openingId, door.openRad) : null;
}

/** How far beyond the wall face the swing side is probed, m (door.rs `SIDE_PROBE_M`). */
const SIDE_PROBE_M = 0.05;

/**
 * `DoorLeaf.swingsInto` for a leaf that opens away from every room of its
 * layout, into the side of its wall where no room is (door.rs `OUTSIDE`: a
 * final exit's door opening outward, the patio door).
 */
export const OUTSIDE = 'outside';

/**
 * The leaf of opening `openingId` turned `openRad` from closed, or null when
 * the layout has no such opening or it has no leaf. Throws on a layout that
 * contradicts itself, as the Rust panics.
 */
export function leafBox(layout: Layout, openingId: string, openRad: number): LeafBox | null {
  const o = layout.openings.find((x) => x.id === openingId);
  const leaf = o?.leaf;
  if (!o || !leaf) return null;
  const w = layout.walls.find((x) => x.id === o.wallId);
  if (!w) throw new Error(`door ${o.id}: the layout has no wall ${o.wallId}`);
  // The side it swings to: its room's, or for OUTSIDE the side no room is on.
  const room = leaf.swingsInto === OUTSIDE ? null : layout.rooms.find((r) => r.id === leaf.swingsInto);
  if (room === undefined) throw new Error(`door ${o.id}: the layout has no room ${leaf.swingsInto}`);
  const inSide = (p: Vec2): boolean =>
    room ? pointInPolygon(p, room.polygon) : !layout.rooms.some((r) => pointInPolygon(p, r.polygon));
  const ax = w.b[0] - w.a[0];
  const ay = w.b[1] - w.a[1];
  const len = Math.hypot(ax, ay);
  const d: Vec2 = [ax / len, ay / len];
  const left: Vec2 = [-d[1], d[0]];
  const halfT = w.thicknessM / 2;
  const mid = o.offsetM + o.widthM / 2;
  const probe = (side: number): Vec2 => {
    const k = side * (halfT + SIDE_PROBE_M);
    return [w.a[0] + d[0] * mid + left[0] * k, w.a[1] + d[1] * mid + left[1] * k];
  };
  const plus = inSide(probe(1));
  const minus = inSide(probe(-1));
  if (plus === minus) throw new Error(`door ${o.id}: ${leaf.swingsInto} is not on one side of wall ${w.id}`);
  const side = plus ? 1 : -1;
  const m: Vec2 = [left[0] * side, left[1] * side];
  const atStart = leaf.hinge === 'Start';
  const sHinge = atStart ? o.offsetM : o.offsetM + o.widthM;
  const e: Vec2 = atStart ? d : [-d[0], -d[1]];
  const hinge: Vec2 = [w.a[0] + d[0] * sHinge + m[0] * halfT, w.a[1] + d[1] * sHinge + m[1] * halfT];
  const sn = Math.sin(openRad);
  const cs = Math.cos(openRad);
  // Hinge to free edge, and swing face to back face.
  const u: Vec2 = [e[0] * cs + m[0] * sn, e[1] * cs + m[1] * sn];
  const v: Vec2 = [-m[0] * cs + e[0] * sn, -m[1] * cs + e[1] * sn];
  const l = o.widthM;
  const t = leaf.thicknessM;
  return {
    centre: [hinge[0] + (u[0] * l) / 2 + (v[0] * t) / 2, hinge[1] + (u[1] * l) / 2 + (v[1] * t) / 2],
    zM: [o.sillM, o.sillM + o.heightM],
    sizeM: [l, t, o.heightM],
    yawRad: Math.atan2(u[1], u[0]),
    hinge,
  };
}
