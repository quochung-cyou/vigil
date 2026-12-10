/**
 * Colours of the point-cloud body and the skeleton overlay.
 *
 * The simulated body in points is indigo-violet for a resident [D]: dense
 * and calm on the warm bed linen, between the resident blue and the
 * detection violet of the palette, and distinct from the warm accent that
 * marks measured people in the sensor clouds (scene/sensors/clouds), so a
 * simulated body is never mistaken for a measurement. Staff keep the
 * palette's green, visitors its grey. The skeleton is warm, to read over
 * both styles.
 */
import type { Role } from '@/data/contract';
import { GLOW, PALETTE } from '@/scene/materials/palette';

/** Resident body points [D]. */
export const RESIDENT_POINTS = '#7c6cff';

export function bodyColor(role: Role): string {
  if (role === 'Resident') return RESIDENT_POINTS;
  if (role === 'Staff') return PALETTE.staff;
  return PALETTE.visitor;
}

/** Rim brightness: past the bloom threshold, the soft silhouette glow. */
export const RIM_GLOW = GLOW.subtle;

/** Skeleton bone dots and joint cores [D]: warm salmon and near-white. */
export const SKELETON_COLOR = '#ff9f7a';
export const JOINT_COLOR = '#fff3ea';
