/**
 * Geometry of the radar view, in world coordinates (x east, y north, z up):
 * where the beam meets the bed, how wide it is there, and where the resident
 * lies. Pure, so the scene components only draw.
 */
import type { PersonFrame, WorldFrame } from '@/data/contract';
import type { Vec2, Vec3 } from '@/lib/vec';

export interface BeamHit {
  point: Vec3;
  /** Distance from the mount along the axis, metres (≤ range). */
  distance: number;
  /** True when the axis reaches the plane within range. */
  reached: boolean;
}

function normalize(v: Vec3): Vec3 {
  const len = Math.hypot(v[0], v[1], v[2]) || 1;
  return [v[0] / len, v[1] / len, v[2] / len];
}

/** Where the beam axis meets the horizontal plane z = planeZ, capped at the range. */
export function beamHit(mount: Vec3, axis: Vec3, planeZ: number, rangeM: number): BeamHit {
  const d = normalize(axis);
  const along = d[2] < -1e-6 ? (planeZ - mount[2]) / d[2] : Infinity;
  const reached = along >= 0 && along <= rangeM;
  const distance = reached ? along : rangeM;
  return {
    point: [mount[0] + d[0] * distance, mount[1] + d[1] * distance, mount[2] + d[2] * distance],
    distance,
    reached,
  };
}

/** Beam radius at a distance for a full field of view in degrees. */
export function beamRadius(distanceM: number, fovDeg: number): number {
  return distanceM * Math.tan(((fovDeg / 2) * Math.PI) / 180);
}

export interface BedPose {
  position: Vec2;
  /** Direction from pelvis to head (contract convention for lying). */
  yawRad: number;
  supportHeightM: number;
}

/** The resident's pose the first time they lie in bed, or null if they never do. */
export function inBedPose(frames: readonly WorldFrame[], residentId: string): BedPose | null {
  for (const frame of frames) {
    const p: PersonFrame | undefined = frame.people.find((q) => q.id === residentId);
    if (p && p.truthState === 'LyingInBed') {
      return { position: p.position, yawRad: p.yawRad, supportHeightM: p.supportHeightM };
    }
  }
  return null;
}
