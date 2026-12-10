/**
 * Where robot-mounted sensors sit on the model. SensorSpec mounts are relative
 * to the base centre at floor level; anything above the base top rides on the
 * head (its height then follows the neck, so only its direction is used).
 */
import type { SensorSpec } from '@/data/contract';
import type { SceneVec3 } from '@/scene/coords';
import type { RobotDimensions } from './robotDimensions';
import { shellRadiusAt } from './shell';

export function isHeadMounted(sensor: SensorSpec, dims: RobotDimensions): boolean {
  return sensor.mount[2] > dims.baseHeight;
}

/** Heading of the sensor axis on the floor plan (0 = straight ahead, + = left). */
export function sensorAzimuth(sensor: SensorSpec): number {
  const [x, y] = sensor.axis;
  return Math.hypot(x, y) < 1e-9 ? 0 : Math.atan2(y, x);
}

/** A body sensor's place on the shell surface, in the body's scene frame. */
export function bodyMountPoint(sensor: SensorSpec, dims: RobotDimensions): SceneVec3 {
  const z = Math.min(sensor.mount[2], dims.baseHeight);
  const r = shellRadiusAt(dims, z);
  const az = sensorAzimuth(sensor);
  return [r * Math.cos(az), z, -r * Math.sin(az)];
}

/** A 360° scanner (LiDAR) is drawn as a band all around the shell. */
export function isAllRound(sensor: SensorSpec): boolean {
  return sensor.fovDeg[0] >= 359;
}
