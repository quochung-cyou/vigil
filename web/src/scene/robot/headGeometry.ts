/**
 * Where things sit on the head: points on its ellipsoid surface from an
 * azimuth (0 = straight ahead, + = to the robot's left) and an elevation
 * (0 = equator, + = up). Returned in the head's scene-local frame
 * (+x ahead, +y up, −z to the robot's left).
 */
import type { SceneVec3 } from '@/scene/coords';
import type { RobotDimensions } from './robotDimensions';

export function headSurfacePoint(
  dims: RobotDimensions,
  azimuthRad: number,
  elevationRad: number,
  lift = 1,
): SceneVec3 {
  const r = dims.head.radius * lift;
  const h = (dims.head.height / 2) * lift;
  const c = Math.cos(elevationRad);
  return [r * c * Math.cos(azimuthRad), h * Math.sin(elevationRad), -r * c * Math.sin(azimuthRad)];
}

/** Azimuth of each LED eye, from the spec's eye spacing (left eye positive). */
export function eyeAzimuth(dims: RobotDimensions): number {
  return Math.asin(Math.min(1, dims.head.eyeSpacing / 2 / dims.head.radius));
}

/** Eyes sit a little above the equator; the camera lens below them. */
export const EYE_ELEVATION = 0.14;
export const LENS_ELEVATION = -0.38;
/** How far the shutter slides sideways when open, in shutter radii. */
export const SHUTTER_TRAVEL = 2.3;
