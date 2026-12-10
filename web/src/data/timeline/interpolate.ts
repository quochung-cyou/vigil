/**
 * Blending between two consecutive WorldFrames.
 *
 * Continuous quantities (positions, heights, speeds, light, door angles) are lerped,
 * headings follow the shortest arc, and discrete values (posture, states,
 * modes, light mode, path, towing, shutter) step: they hold the earlier
 * frame's value until the next frame takes over. People or objects present in
 * only one frame are not blended.
 */
import type { DoorFrame, ObjectFrame, PersonFrame, RobotState, WorldFrame } from '@/data/contract';
import type { Vec2 } from '@/lib/vec';
import { lerp, lerpAngle } from '@/lib/math';
import { interpolateBody } from './bodyPose';

/**
 * A person or object that jumps further than this between two frames
 * (e.g. re-identified, or stepped through a door between samples) is not
 * blended, so it never slides through walls.
 */
export const TELEPORT_DISTANCE_M = 1.0;

export function lerpVec2(a: Vec2, b: Vec2, alpha: number): Vec2 {
  return [lerp(a[0], b[0], alpha), lerp(a[1], b[1], alpha)];
}

function jumped(a: Vec2, b: Vec2): boolean {
  return Math.hypot(b[0] - a[0], b[1] - a[1]) > TELEPORT_DISTANCE_M;
}

export function interpolatePerson(a: PersonFrame, b: PersonFrame, alpha: number): PersonFrame {
  if (jumped(a.position, b.position)) return a;
  return {
    ...a,
    position: lerpVec2(a.position, b.position, alpha),
    yawRad: lerpAngle(a.yawRad, b.yawRad, alpha),
    supportHeightM: lerp(a.supportHeightM, b.supportHeightM, alpha),
    breathM: lerp(a.breathM, b.breathM, alpha),
    breathAbdomenM: lerp(a.breathAbdomenM ?? 0, b.breathAbdomenM ?? 0, alpha),
    body: interpolateBody(a.body, b.body, alpha),
  };
}

export function interpolateObject(a: ObjectFrame, b: ObjectFrame, alpha: number): ObjectFrame {
  if (jumped(a.position, b.position)) return a;
  return {
    ...a,
    position: lerpVec2(a.position, b.position, alpha),
    yawRad: lerpAngle(a.yawRad, b.yawRad, alpha),
  };
}

export function interpolateRobot(a: RobotState, b: RobotState, alpha: number): RobotState {
  return {
    ...a,
    position: lerpVec2(a.position, b.position, alpha),
    yawRad: lerpAngle(a.yawRad, b.yawRad, alpha),
    linearSpeedMS: lerp(a.linearSpeedMS, b.linearSpeedMS, alpha),
    neckM: lerp(a.neckM, b.neckM, alpha),
    headPitchRad: lerp(a.headPitchRad, b.headPitchRad, alpha),
    batteryPct: lerp(a.batteryPct, b.batteryPct, alpha),
  };
}

function blendById<T extends { id: string }>(
  as: readonly T[],
  bs: readonly T[],
  alpha: number,
  blend: (a: T, b: T, alpha: number) => T,
): T[] {
  return as.map((a) => {
    const b = bs.find((candidate) => candidate.id === a.id);
    return b ? blend(a, b, alpha) : a;
  });
}

/** A door's opening angle, 0..π/2: lerped (it never wraps), as the keyframes blend it. */
export function interpolateDoor(a: DoorFrame, b: DoorFrame, alpha: number): DoorFrame {
  return { ...a, openRad: lerp(a.openRad, b.openRad, alpha) };
}

/** Blend frame `a` toward frame `b`; `t` is set from the two frame times. */
export function interpolateFrame(a: WorldFrame, b: WorldFrame, alpha: number): WorldFrame {
  if (alpha <= 0 || a === b) return a;
  if (alpha >= 1) return b;
  return {
    t: lerp(a.t, b.t, alpha),
    people: blendById(a.people, b.people, alpha, interpolatePerson),
    robot: interpolateRobot(a.robot, b.robot, alpha),
    objects: blendById(a.objects, b.objects, alpha, interpolateObject),
    roomLight: lerp(a.roomLight, b.roomLight, alpha),
    // A frame without doors (every recording before door leaves) stays without.
    ...(a.doors ? { doors: blendById(a.doors, b.doors ?? [], alpha, interpolateDoor) } : {}),
  };
}
