/**
 * The one place where world coordinates become three.js coordinates.
 *
 * World (contract): x east, y north, z up, metres; yaw counter-clockwise
 * from +x about +z.  Scene (three.js): y up.  The mapping is the proper
 * rotation (x, y, z) → (x, z, −y), so:
 *   - a floor point [x, y] at height z sits at (x, z, −y);
 *   - a world yaw is the same angle about the scene +y axis;
 *   - a shape drawn in the world XY plane becomes a floor shape when rotated
 *     by FLOOR_ROTATION (−90° about x).
 */
import type { Vec2, Vec3 } from '@/lib/vec';

export type SceneVec3 = [number, number, number];

/** Floor-plan point (and optional height) → scene position. */
export function toScene(p: Vec2, z = 0): SceneVec3 {
  return [p[0], z, -p[1]];
}

/** World point [x, y, z] → scene position. */
export function toSceneVec(p: Vec3): SceneVec3 {
  return [p[0], p[2], -p[1]];
}

/** World direction [x, y, z] → scene direction (same mapping, no translation). */
export const toSceneDir = toSceneVec;

/** World box size [along x, along y, height] → scene box args [x, y(up), z]. */
export function toSceneSize(size: Vec3): SceneVec3 {
  return [size[0], size[2], size[1]];
}

/** World yaw → rotation about the scene y axis (identical by construction). */
export function yawToScene(yawRad: number): number {
  return yawRad;
}

/** Euler that lays a world-XY shape (THREE.Shape) onto the scene floor. */
export const FLOOR_ROTATION: SceneVec3 = [-Math.PI / 2, 0, 0];

/**
 * Allocation-free variant for hot loops (point clouds): writes the scene
 * coordinates of world (x, y, z) into `out` at `offset`.
 */
export function writeSceneVec(
  out: Float32Array,
  offset: number,
  x: number,
  y: number,
  z: number,
): void {
  out[offset] = x;
  out[offset + 1] = z;
  out[offset + 2] = -y;
}

/** Scene position → floor-plan point (inverse of toScene, dropping height). */
export function fromScene(p: { x: number; z: number }): Vec2 {
  return [p.x, -p.z];
}
