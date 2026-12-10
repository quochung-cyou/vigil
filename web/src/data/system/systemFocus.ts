/**
 * The System page's one stage, level by level: the apartment, a device in
 * it, the board in the device, the chip on the board. Each focus names
 * what the camera frames and where it sits in the breadcrumb. Pure: the
 * points to frame come from the hardware and the install poses.
 */
import { Matrix4, Vector3 } from 'three';
import { pointInPolygon } from '@/lib/geometry2d';
import type { Layout } from '@/data/contract';
import type { Vec3 } from '@/lib/vec';
import type { DeviceHardware, HardwareId, Part } from './systemHardware';
import { chainMatrix, chainTo, installMatrix, type Install } from './systemPlacement';

export type FocusId =
  | 'apartment'
  | 'room-node'
  | 'room-node/board'
  | 'room-node/soc'
  | 'ceiling-radar'
  | 'robot'
  | 'robot/board'
  | 'robot/soc'
  | 'robot/safety'
  | 'pendant';

export interface FocusSpec {
  label: string;
  parent: FocusId | null;
  /** The hardware and part it frames (null: the whole device, or the apartment). */
  device: HardwareId | null;
  part: string | null;
}

export const FOCUS: Record<FocusId, FocusSpec> = {
  apartment: { label: 'Apartment', parent: null, device: null, part: null },
  'room-node': { label: 'Room node', parent: 'apartment', device: 'room-node', part: 'enclosure' },
  'room-node/board': { label: 'Raspberry Pi 5', parent: 'room-node', device: 'room-node', part: 'pi5' },
  'room-node/soc': { label: 'BCM2712 SoC', parent: 'room-node/board', device: 'room-node', part: 'pi5.soc' },
  'ceiling-radar': { label: 'Ceiling radar', parent: 'apartment', device: 'ceiling-radar', part: 'housing' },
  robot: { label: 'Robot', parent: 'apartment', device: null, part: null },
  'robot/board': { label: 'Raspberry Pi 5', parent: 'robot', device: 'robot-compute', part: 'pi5' },
  'robot/soc': { label: 'BCM2712 SoC', parent: 'robot/board', device: 'robot-compute', part: 'pi5.soc' },
  'robot/safety': { label: 'Safety controller', parent: 'robot', device: 'robot-compute', part: 'tms570' },
  pendant: { label: 'E-Call pendant', parent: 'apartment', device: 'pendant', part: 'enclosure' },
};

export const FOCUS_IDS = Object.keys(FOCUS) as FocusId[];

export function isFocusId(v: string | null | undefined): v is FocusId {
  return typeof v === 'string' && (FOCUS_IDS as string[]).includes(v);
}

/** From the apartment down to `id`. */
export function focusTrail(id: FocusId): FocusId[] {
  const trail: FocusId[] = [];
  for (let f: FocusId | null = id; f; f = FOCUS[f].parent) trail.unshift(f);
  return trail;
}

/** Is `inner` this focus or below it (the room node is open while its board or chip is framed)? */
export function within(focus: FocusId, outer: FocusId): boolean {
  return focusTrail(focus).includes(outer);
}

/** How far down a focus is: 0 apartment, 1 device, 2 board, 3 chip. */
export function focusDepth(id: FocusId): number {
  return focusTrail(id).length - 1;
}

/** World corners of a part's envelope (its size from the bottom-face centre up), plus `above` metres. */
export function partCorners(chain: readonly Part[], device: Matrix4, above = 0): Vec3[] {
  const last = chain[chain.length - 1];
  if (!last) return [];
  const m = new Matrix4().multiplyMatrices(device, chainMatrix(chain));
  const [w, d, h] = last.size;
  const out: Vec3[] = [];
  const v = new Vector3();
  for (const sx of [-0.5, 0.5])
    for (const sy of [-0.5, 0.5])
      for (const z of [0, h + above]) {
        v.set(sx * w, sy * d, z).applyMatrix4(m);
        out.push([v.x, v.y, v.z]);
      }
  return out;
}

/** World direction the framed part's top face looks along (its +z), or null where a focus frames no part. */
export function focusNormal(
  id: FocusId,
  hardware: Record<HardwareId, DeviceHardware>,
  installs: Partial<Record<HardwareId, Install>>,
): Vec3 | null {
  const spec = FOCUS[id];
  if (!spec.device || !spec.part) return null;
  const install = installs[spec.device];
  if (!install) return null;
  const m = new Matrix4().multiplyMatrices(installMatrix(install), chainMatrix(chainTo(hardware[spec.device], spec.part)));
  const n = new Vector3(0, 0, 1).transformDirection(m);
  return [n.x, n.y, n.z];
}

/**
 * The viewing azimuth for a board or chip: face-on when it stands on a wall (its top face
 * looking sideways, so the camera stands in front of the components), else `fallback`
 * (a board lying flat is seen from the stage's diagonal like everything else). `inRoom`
 * says whether the side the face looks at is inside the apartment: a camera is never put
 * behind a wall, so a board facing the wall keeps the fallback.
 */
export function facingAzimuth(normal: Vec3 | null, fallback: number, inRoom: (dir: Vec3) => boolean = () => true): number {
  if (!normal || Math.abs(normal[2]) > 0.7 || !inRoom(normal)) return fallback;
  return Math.atan2(normal[1], normal[0]);
}

/** Whether a point a little in front of a framed part (along `dir`, metres) is inside one of the apartment's rooms. */
export function inFront(points: readonly Vec3[], rooms: Layout['rooms'], dir: Vec3, ahead = 0.3): boolean {
  if (points.length === 0) return false;
  let cx = 0;
  let cy = 0;
  for (const p of points) {
    cx += p[0] / points.length;
    cy += p[1] / points.length;
  }
  const q: [number, number] = [cx + dir[0] * ahead, cy + dir[1] * ahead];
  return rooms.some((r) => pointInPolygon(q, r.polygon));
}

/** The world points a focus frames, or null for the apartment (the rig's default frame). */
export function focusPoints(
  id: FocusId,
  hardware: Record<HardwareId, DeviceHardware>,
  installs: Partial<Record<HardwareId, Install>>,
  /** The robot's body box (radius, height) at its install, for the whole-robot focus. */
  robot: { install: Install; radius: number; height: number } | null,
): Vec3[] | null {
  if (id === 'apartment') return null;
  if (id === 'robot') {
    if (!robot) return null;
    const [x, y] = robot.install.position;
    const r = robot.radius;
    return [
      [x - r, y - r, 0],
      [x + r, y + r, robot.height],
      [x - r, y + r, 0],
      [x + r, y - r, robot.height],
    ];
  }
  const spec = FOCUS[id];
  if (!spec.device || !spec.part) return null;
  const install = installs[spec.device];
  if (!install) return null;
  // Chips are framed with the process blocks above them (a few millimetres).
  const above = id.endsWith('/soc') ? 0.004 : 0;
  return partCorners(chainTo(hardware[spec.device], spec.part), installMatrix(install), above);
}
