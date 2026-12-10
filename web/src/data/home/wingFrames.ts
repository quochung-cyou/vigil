/**
 * The wing at any time between its 2 Hz frames, blended like an episode
 * frame (data/timeline/interpolate): positions, heights and door angles lerp, headings
 * take the shortest arc, discrete values (posture, states, modes, light)
 * hold the earlier frame's value. Anyone who jumps further than
 * TELEPORT_DISTANCE_M between frames is not blended, so nobody slides
 * through a wall.
 */
import type { WingFrame, WingObject, WingPerson, WingRobot } from '@/data/contract';
import { bracket } from '@/data/timeline/frameIndex';
import { interpolateDoor, lerpVec2, TELEPORT_DISTANCE_M } from '@/data/timeline/interpolate';
import type { Vec2 } from '@/lib/vec';
import { lerp, lerpAngle } from '@/lib/math';

function jumped(a: Vec2, b: Vec2): boolean {
  return Math.hypot(b[0] - a[0], b[1] - a[1]) > TELEPORT_DISTANCE_M;
}

export function blendPerson(a: WingPerson, b: WingPerson, alpha: number): WingPerson {
  if (jumped(a.position, b.position)) return a;
  return {
    ...a,
    position: lerpVec2(a.position, b.position, alpha),
    yawRad: lerpAngle(a.yawRad, b.yawRad, alpha),
    supportHeightM: lerp(a.supportHeightM, b.supportHeightM, alpha),
  };
}

export function blendRobot(a: WingRobot, b: WingRobot, alpha: number): WingRobot {
  if (jumped(a.position, b.position)) return a;
  return {
    ...a,
    position: lerpVec2(a.position, b.position, alpha),
    yawRad: lerpAngle(a.yawRad, b.yawRad, alpha),
    linearSpeedMS: lerp(a.linearSpeedMS, b.linearSpeedMS, alpha),
    neckM: lerp(a.neckM, b.neckM, alpha),
    batteryPct: lerp(a.batteryPct, b.batteryPct, alpha),
  };
}

export function blendObject(a: WingObject, b: WingObject, alpha: number): WingObject {
  if (jumped(a.position, b.position)) return a;
  return {
    ...a,
    position: lerpVec2(a.position, b.position, alpha),
    yawRad: lerpAngle(a.yawRad, b.yawRad, alpha),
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

/** The wing at time `t` (clamped to the recording); null without frames. */
export function sampleWingFrame(frames: readonly WingFrame[], t: number): WingFrame | null {
  const br = bracket(frames, t);
  if (!br) return null;
  const a = frames[br.i0] as WingFrame;
  const b = frames[br.i1] as WingFrame;
  if (br.alpha <= 0 || a === b) return a;
  if (br.alpha >= 1) return b;
  return {
    t: lerp(a.t, b.t, br.alpha),
    people: blendById(a.people, b.people, br.alpha, blendPerson),
    robots: blendById(a.robots, b.robots, br.alpha, blendRobot),
    objects: blendById(a.objects, b.objects, br.alpha, blendObject),
    // Door angles lerp as an apartment frame's do; a wing file without doors stays without.
    ...(a.doors ? { doors: blendById(a.doors, b.doors ?? [], br.alpha, interpolateDoor) } : {}),
  };
}
