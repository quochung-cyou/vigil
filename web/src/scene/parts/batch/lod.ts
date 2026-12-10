/**
 * Choosing a detail level from the camera. The scene cameras are long-lens
 * perspective cameras, so the scale (screen pixels per metre) is nearly
 * uniform across the frame: one level is chosen per frame from the scale at
 * the point the camera looks at, with hysteresis so a slow zoom never
 * flickers between levels.
 */
import { Plane, Ray, Vector3, type Camera, type PerspectiveCamera } from 'three';
import type { DetailLevel } from './lodGeometry';

export interface LodConfig {
  /** Full detail at or above this scale, CSS px per metre [D]. */
  highPxPerM: number;
  /** Reduced detail (level 1) at or above this scale; below it level 2 [D]. */
  midPxPerM: number;
  /** Spatial cell size for per-cell batches, metres (frustum culling in close views) [D]. */
  cellM: number;
  /** Relative margin a scale must cross before the level changes again [D]. */
  hysteresis: number;
}

/**
 * Detail for whole-floor scenes (the care-home wing) [D]: at 120 px/m a
 * 10 cm leaf or cushion bevel spans 12 px and gets full detail; at 45 px/m
 * (4.5 px) level 1; whole-floor views (about 20 px/m) level 2.
 */
export const FLOOR_LOD: LodConfig = { highPxPerM: 120, midPxPerM: 45, cellM: 6, hysteresis: 0.12 };

const FLOOR = new Plane(new Vector3(0, 1, 0), 0);
const ray = new Ray();
const hit = new Vector3();
const forward = new Vector3();

/**
 * Screen scale (CSS px per metre) at the point where the camera's view axis
 * meets the floor (scene y = 0), or at `fallbackM` metres ahead when it
 * does not meet it. Allocation-free.
 */
export function pxPerMetre(camera: Camera, viewportHeightPx: number, fallbackM = 10): number {
  const cam = camera as PerspectiveCamera;
  if (!cam.isPerspectiveCamera) return Infinity;
  camera.getWorldPosition(ray.origin);
  camera.getWorldDirection(forward);
  ray.direction.copy(forward);
  const d = ray.intersectPlane(FLOOR, hit) ? ray.origin.distanceTo(hit) : fallbackM;
  const halfFov = ((cam.fov * Math.PI) / 180) * 0.5;
  const metresTall = 2 * Math.max(1e-3, d) * Math.tan(halfFov) / Math.max(1e-6, cam.zoom);
  return viewportHeightPx / metresTall;
}

/** The level for a scale, keeping `current` until the scale clears its band by the hysteresis. */
export function chooseLevel(pxPerM: number, current: DetailLevel, lod: LodConfig): DetailLevel {
  const up = 1 + lod.hysteresis;
  const down = 1 - lod.hysteresis;
  const raw: DetailLevel = pxPerM >= lod.highPxPerM ? 0 : pxPerM >= lod.midPxPerM ? 1 : 2;
  if (raw === current) return current;
  // Moving to finer detail needs the scale clearly above the boundary, coarser clearly below.
  if (raw < current) {
    const boundary = raw === 0 ? lod.highPxPerM : lod.midPxPerM;
    return pxPerM >= boundary * up ? raw : current;
  }
  const boundary = current === 0 ? lod.highPxPerM : lod.midPxPerM;
  return pxPerM < boundary * down ? raw : current;
}

/** The spatial cell of a scene-space point (x, z on the floor). */
export function cellKey(x: number, z: number, cellM: number): string {
  return `${Math.floor(x / cellM)},${Math.floor(z / cellM)}`;
}
