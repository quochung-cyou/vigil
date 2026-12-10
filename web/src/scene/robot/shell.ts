import type { RobotDimensions } from './robotDimensions';

/**
 * Radius of the outer shell at height z: the body cylinder up to the seam,
 * then the dome's sphere. Zero above the dome; used to seat parts on the shell.
 */
export function shellRadiusAt(dims: RobotDimensions, z: number): number {
  if (z <= dims.bodyTop) return dims.baseRadius;
  if (z >= dims.baseHeight) return 0;
  const centre = dims.baseHeight - dims.domeSphereRadius;
  const dz = z - centre;
  return Math.sqrt(Math.max(0, dims.domeSphereRadius ** 2 - dz ** 2));
}
