/**
 * From wing frames to what the shared scene components draw: person frames
 * for the figures, robot poses for the robot model, the walking aid of each
 * apartment, and staff trails. Pure; the write* functions fill a caller's
 * object or buffer so render loops allocate nothing.
 */
import type {
  Furniture,
  Layout,
  PersonFrame,
  Role,
  WingFrame,
  WingPerson,
  WingRecording,
  WingRobot,
} from '@/data/contract';
import { countBefore } from '@/data/timeline/frameIndex';
import type { Vec2 } from '@/lib/vec';
import { writeSceneVec } from '@/scene/coords';
import type { RobotPose } from '@/scene/robot/robotPose';

export interface CastMember {
  id: string;
  role: Role;
}

/** Everyone who appears in the wing night (residents, night staff), sorted by id. */
export function wingCast(wing: WingRecording): CastMember[] {
  const seen = new Map<string, Role>();
  for (const f of wing.frames)
    for (const p of f.people) if (!seen.has(p.id)) seen.set(p.id, p.role);
  return [...seen.entries()]
    .map(([id, role]) => ({ id, role }))
    .sort((a, b) => a.id.localeCompare(b.id));
}

/**
 * A person frame for the shared figures. The wing records no chest motion
 * at 2 Hz, so `breathM` stays 0: the figure does not breathe rather than
 * show invented motion.
 */
export function emptyPersonFrame(id: string, role: Role): PersonFrame {
  return {
    id,
    role,
    position: [0, 0],
    yawRad: 0,
    supportHeightM: 0,
    posture: 'Standing',
    truthState: 'Standing',
    breathM: 0,
  };
}

export function writePersonFrame(p: WingPerson, out: PersonFrame): PersonFrame {
  out.position = p.position;
  out.yawRad = p.yawRad;
  out.supportHeightM = p.supportHeightM;
  out.posture = p.posture;
  out.truthState = p.truthState;
  return out;
}

/**
 * The wing records neither head pitch nor the head camera's shutter: the
 * head stays level and the shutter closed (the privacy default).
 */
export function emptyRobotPose(): RobotPose {
  return {
    position: [0, 0],
    yawRad: 0,
    neckM: 0,
    headPitchRad: 0,
    light: 'Off',
    shutterOpen: false,
  };
}

export function writeRobotPose(r: WingRobot, out: RobotPose): RobotPose {
  out.position = r.position;
  out.yawRad = r.yawRad;
  out.neckM = r.neckM;
  out.light = r.light;
  return out;
}

/** The walking aid of an apartment in the wing layout ("apt-1/walker"). */
export function walkerOf(layout: Layout, apartmentId: string): Furniture | null {
  return (
    layout.furniture.find((f) => f.kind === 'Walker' && f.id.startsWith(`${apartmentId}/`)) ?? null
  );
}

/** The layout without movable furniture (drawn from the frames instead). */
export function withoutMovables(layout: Layout): Layout {
  return { ...layout, furniture: layout.furniture.filter((f) => !f.movable) };
}

/**
 * Write the scene positions of `personId` over the last `windowS` seconds
 * (the recorded frames before t, then `now`) into `out` (xyz, `lift` above the
 * floor). Returns the number of points written (at most out.length / 3).
 */
export function writeTrail(
  frames: readonly WingFrame[],
  personId: string,
  t: number,
  windowS: number,
  now: Vec2 | null,
  lift: number,
  out: Float32Array,
): number {
  const capacity = Math.floor(out.length / 3);
  const reserve = now ? 1 : 0;
  let first = countBefore(frames, t - windowS);
  // Recorded frames strictly before t; `now` stands for t itself.
  const last = countBefore(frames, t);
  first = Math.max(first, last - (capacity - reserve));
  let n = 0;
  for (let i = first; i < last; i += 1) {
    const p = (frames[i] as WingFrame).people.find((x) => x.id === personId);
    if (!p) continue;
    writeSceneVec(out, n * 3, p.position[0], p.position[1], lift);
    n += 1;
  }
  if (now && n < capacity) {
    writeSceneVec(out, n * 3, now[0], now[1], lift);
    n += 1;
  }
  return n;
}
