/**
 * Where the twin's single perspective camera is heading. Architectural
 * presets frame world points from the preferred azimuth with the long lens
 * (cameraMath.fitDistance); the sensor preset is the ceiling camera's own
 * pose (sensorView.ts). Pure: the rig only animates toward these goals.
 */
import type { Vec3 } from '@/lib/vec';
import type { SceneVec3 } from '@/scene/coords';
import { centerOf, fitDistance, type ViewBasis } from './cameraMath';

export interface ArchGoal {
  /** What the camera looks at (scene). */
  target: SceneVec3;
  /** Camera position minus target (scene): along −forward, `distance` long. */
  offset: SceneVec3;
  distance: number;
}

export function archGoal(
  points: readonly Vec3[],
  basis: ViewBasis,
  focal: number,
  width: number,
  height: number,
  margin: number,
): ArchGoal {
  const target = centerOf(points);
  const distance = fitDistance(points, target, basis, focal, width, height, margin);
  const [fx, fy, fz] = basis.forward;
  return { target, offset: [-fx * distance, -fy * distance, -fz * distance], distance };
}

/**
 * Near/far planes for a camera this far from what it looks at: near scales
 * with distance so the depth buffer keeps millimetre precision at the long
 * lens's 40+ m, and stays at 5 cm close up (the ceiling camera's pose).
 */
export function clipPlanes(distance: number): { near: number; far: number } {
  return { near: Math.min(20, Math.max(0.05, distance * 0.25)), far: distance * 2 + 40 };
}

/** Zoom limits as pixels per metre at the orbit target. */
export const ORBIT_MIN_PX_PER_M = 20;
export const ORBIT_MAX_PX_PER_M = 600;

/**
 * Orbit dolly limits equivalent to the former orthographic zoom limits
 * (pixels per metre at the target): a perspective camera at distance d
 * shows f/d pixels per metre there.
 */
export function orbitLimits(
  focal: number,
  minPxPerM = ORBIT_MIN_PX_PER_M,
  maxPxPerM = ORBIT_MAX_PX_PER_M,
): { minDistance: number; maxDistance: number } {
  return { minDistance: focal / maxPxPerM, maxDistance: focal / minPxPerM };
}
