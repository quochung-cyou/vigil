/**
 * Pure rules that drive a rigged human from a PersonFrame
 * (assets/humans/INTEGRATION.md): which character a person is, which clip
 * their state plays, how fast a walk cycle runs so the feet keep pace with
 * the ground, and how the figure turns.
 */
import type { LyingSide, PersonState, Posture, Role } from '@/data/contract';
import { hashString } from '@/lib/random';
import type { DetailLevel } from '@/scene/parts/batch';
import { RESIDENT_CHARACTERS, STAFF_CHARACTERS } from './humanManifest';
import type { CharacterId, Gait, Lod } from './humanManifest';

/**
 * The human level of detail for a scene detail level (scene/parts/batch:
 * 0 full, 1 reduced, 2 far), so a figure follows the same level as its room.
 */
export function lodForLevel(level: DetailLevel): Lod {
  return level === 0 ? 'lod0' : level === 1 ? 'lod1' : 'lod2';
}

/** Clip names carried by every character file. */
export type ClipName =
  | 'LyingInBed'
  | 'LyingLeft'
  | 'LyingRight'
  | 'LyingProne'
  | 'SittingInBed'
  | 'SittingOnBedEdge'
  | 'SittingInChair'
  | 'Standing'
  | 'StandingUpright'
  | 'Walking'
  | 'WalkingBrisk'
  | 'WalkingWithAid'
  | 'Kneeling'
  | 'KneelToHelp'
  | 'SittingOnFloor'
  | 'LyingOnFloor';

export const WALK_CLIPS: ReadonlySet<ClipName> = new Set([
  'Walking',
  'WalkingBrisk',
  'WalkingWithAid',
]);

/** Seconds to cross-fade between two clips (INTEGRATION.md). */
export const CROSSFADE_S = 0.35;
/** Walk cycles never run faster than this multiple of their natural speed [D]. */
export const MAX_WALK_TIME_SCALE = 2.5;

/**
 * The character drawn for a person: staff one of STAFF_CHARACTERS, residents
 * and visitors one of RESIDENT_CHARACTERS, fixed per id by its hash, exactly as
 * vigil-body `rig::character_for` picks (the same person looks the same on
 * every page and in the camera image).
 */
export function characterFor(id: string, role: Role): CharacterId {
  const pool = role === 'Staff' ? STAFF_CHARACTERS : RESIDENT_CHARACTERS;
  const pick = pool[hashString(id) % pool.length];
  if (pick === undefined) throw new Error('characterFor: empty character pool');
  return pick;
}

/** The clip a state plays (INTEGRATION.md table; staff use their own stand, walk and kneel). */
/**
 * The clip a person plays now: their state's clip, and in bed the one for
 * the side they lie on (vigil-body `rig::clip_for_person`).
 */
export function clipForPerson(state: PersonState, role: Role, lyingSide?: LyingSide, posture?: Posture): ClipName {
  if (state === 'LyingInBed') {
    if (lyingSide === 'Left') return 'LyingLeft';
    if (lyingSide === 'Right') return 'LyingRight';
    if (lyingSide === 'Prone') return 'LyingProne';
  }
  // Seated on the toilet: the chair sit at the seat's height (no toilet clip yet).
  if (state === 'InBathroom' && posture === 'Sitting') return 'SittingInChair';
  return clipFor(state, role);
}

export function clipFor(state: PersonState, role: Role): ClipName {
  const staff = role === 'Staff';
  switch (state) {
    case 'LyingInBed':
      return 'LyingInBed';
    case 'SittingInBed':
      return 'SittingInBed';
    case 'SittingOnBedEdge':
      return 'SittingOnBedEdge';
    case 'SittingInChair':
    case 'SittingInWheelchair':
    case 'InCommonArea':
      return 'SittingInChair';
    case 'Walking':
      return staff ? 'WalkingBrisk' : 'Walking';
    case 'WalkingWithAid':
      return 'WalkingWithAid';
    case 'Kneeling':
      return staff ? 'KneelToHelp' : 'Kneeling';
    case 'SittingOnFloor':
      return 'SittingOnFloor';
    case 'LyingOnFloor':
      return 'LyingOnFloor';
    case 'Standing':
    case 'InBathroom':
    case 'OutOfView':
      return staff ? 'StandingUpright' : 'Standing';
  }
}

/**
 * Walk-cycle time scale so the stance foot keeps pace with the ground:
 * measured speed over the clip's natural speed, clamped to [0, MAX].
 */
export function walkTimeScale(speedMps: number, gait: Gait | undefined): number {
  if (!gait || !(gait.speedMps > 0) || !(speedMps > 0)) return 0;
  return Math.min(MAX_WALK_TIME_SCALE, speedMps / gait.speedMps);
}

/**
 * Scene rotation about +Y for a figure that faces +Z, from the simulator's
 * yaw θ (facing world (cos θ, sin θ), i.e. scene (cos θ, 0, −sin θ)).
 */
export function figureYaw(simYawRad: number): number {
  return simYawRad + Math.PI / 2;
}

/** Turn `current` toward `target` along the shorter arc, exponentially at `rate` per second. */
export function dampAngle(current: number, target: number, rate: number, dt: number): number {
  const delta = Math.atan2(Math.sin(target - current), Math.cos(target - current));
  return current + delta * (1 - Math.exp(-rate * dt));
}

/** Exponential smoothing of a measured speed, ignoring jumps (seeks) above `jumpMps`. */
export function smoothSpeed(
  prev: number,
  measured: number,
  dt: number,
  tauS: number,
  jumpMps: number,
): number {
  if (!(dt > 0) || !Number.isFinite(measured) || measured > jumpMps) return prev;
  return prev + (measured - prev) * (1 - Math.exp(-dt / tauS));
}
