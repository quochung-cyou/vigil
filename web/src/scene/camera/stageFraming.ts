/**
 * The stage kit's camera language, shared by every 3D page: one elevation,
 * one easing, one insets contract, and three subject scales.
 *
 *  - building: a whole care home or several homes (long lens, wide limits);
 *  - apartment: one apartment or room (the twin's long lens, ISO_FOV_DEG);
 *  - object: one device on a table (the robot, the ceiling node);
 *  - macro: from an apartment down to one chip on the same stage (the System page).
 *
 * Every scale looks from the same elevation (ISO_ELEVATION) and eases with
 * the same rate, so moving between pages never changes the camera's
 * character, only how far back it stands. Framing fits a set of world points
 * into the free part of the screen (the canvas minus panel insets); the same
 * call frames an event (the points of a fallen resident and the robot) when a
 * page passes `focus` points. Pure: StageCameraRig only animates toward these
 * goals.
 */
import type { Vec3 } from '@/lib/vec';
import { archGoal, clipPlanes, orbitLimits, type ArchGoal } from './cameraGoal';
import { focalPx, ISO_ELEVATION, ISO_FOV_DEG, viewBasis } from './cameraMath';
import type { ScreenInsets } from './insets';

export type StageScale = 'building' | 'apartment' | 'object' | 'macro';

export interface StageScaleSpec {
  /** Vertical field of view, degrees. */
  fovDeg: number;
  /** Free margin left around the framed points, as a fraction of the free area. */
  margin: number;
  /** Dolly limits as pixels per metre at the orbit target (independent of the canvas size). */
  minPxPerM: number;
  maxPxPerM: number;
  /** Orbit polar limits, radians from straight up (OrbitControls convention). */
  minPolar: number;
  maxPolar: number;
  /** Auto-orbit speed for idle pages (OrbitControls units; 2.0 = 30 s per turn at 60 fps). */
  autoOrbitSpeed: number;
}

/** Glide rate of every stage camera, 1/s [D]: the twin's rate (IsoCameraRig GLIDE_RATE). */
export const STAGE_GLIDE_RATE = 3.2;
/** One elevation for every stage [D]: the twin's architectural view. */
export const STAGE_ELEVATION = ISO_ELEVATION;
/** Default azimuth, radians [D]: the south-east diagonal (cameraMath convention). */
export const STAGE_AZIMUTH = (7 * Math.PI) / 4;

/** [D] per scale: lenses chosen so each subject reads at a comfortable size. */
export const STAGE_SCALES: Record<StageScale, StageScaleSpec> = {
  building: {
    fovDeg: ISO_FOV_DEG,
    margin: 0.06,
    minPxPerM: 4,
    maxPxPerM: 240,
    minPolar: 0.35,
    maxPolar: 1.25,
    autoOrbitSpeed: 0.15,
  },
  apartment: {
    fovDeg: ISO_FOV_DEG,
    margin: 0.1,
    minPxPerM: 20,
    maxPxPerM: 600,
    minPolar: 0.35,
    maxPolar: 1.25,
    autoOrbitSpeed: 0.35,
  },
  object: {
    fovDeg: 24,
    margin: 0.14,
    minPxPerM: 150,
    maxPxPerM: 3000,
    minPolar: 0.45,
    maxPolar: 1.45,
    autoOrbitSpeed: 0.35,
  },
  // One lens from a whole apartment down to one chip on the same stage (the System page):
  // the dolly limits span both, so moving between levels never clamps the glide.
  macro: {
    fovDeg: 20,
    margin: 0.12,
    minPxPerM: 12,
    maxPxPerM: 120000,
    minPolar: 0.2,
    maxPolar: 1.4,
    autoOrbitSpeed: 0.35,
  },
};

export interface FreeViewport {
  width: number;
  height: number;
}

/** The least free area the framing works with, px either way (StageLayout's breakpoint keeps it). */
export const FREE_VIEWPORT_MIN = 200;

/** The part of the canvas not covered by panels (never below FREE_VIEWPORT_MIN either way). */
export function freeViewport(width: number, height: number, insets?: ScreenInsets): FreeViewport {
  const { top = 0, right = 0, bottom = 0, left = 0 } = insets ?? {};
  return {
    width: Math.max(FREE_VIEWPORT_MIN, width - left - right),
    height: Math.max(FREE_VIEWPORT_MIN, height - top - bottom),
  };
}

/**
 * Projection shift (pixels) that centres the camera's target in the free
 * area: PerspectiveCamera.setViewOffset(width, height, x, y, width, height).
 */
export function insetShift(insets?: ScreenInsets): { x: number; y: number } {
  const { top = 0, right = 0, bottom = 0, left = 0 } = insets ?? {};
  return { x: (right - left) / 2, y: (bottom - top) / 2 };
}

export interface StageGoal extends ArchGoal {
  fovDeg: number;
  near: number;
  far: number;
}

/**
 * Where a stage camera heads to frame `points` (world) at `scale`, seen from
 * `azimuth`, on a canvas of width × height with these insets.
 */
export function stageGoal(
  points: readonly Vec3[],
  scale: StageScale,
  width: number,
  height: number,
  insets?: ScreenInsets,
  azimuth = STAGE_AZIMUTH,
): StageGoal {
  const spec = STAGE_SCALES[scale];
  const free = freeViewport(width, height, insets);
  const focal = focalPx(height, spec.fovDeg);
  const basis = viewBasis(azimuth, STAGE_ELEVATION);
  const goal = archGoal(points, basis, focal, free.width, free.height, spec.margin);
  const clip = clipPlanes(goal.distance);
  return { ...goal, fovDeg: spec.fovDeg, near: clip.near, far: clip.far };
}

/** Orbit dolly limits for this scale on a canvas this tall. */
export function stageOrbitLimits(
  scale: StageScale,
  height: number,
): { minDistance: number; maxDistance: number } {
  const spec = STAGE_SCALES[scale];
  return orbitLimits(focalPx(height, spec.fovDeg), spec.minPxPerM, spec.maxPxPerM);
}
