/**
 * LiDAR scans in the world frame. Ray i leaves the scanner (`lidarMountXM`
 * ahead of the robot position on its heading; 0 in older recordings) at
 * heading `yawRad + i·step` (counter-clockwise), in a horizontal plane at
 * the mount height; ranges are millimetres, 0 means no return (see `LidarSpec`).
 */
import type { LidarSpec, RobotState, WorldFrame } from '@/data/contract';
import { indexAtOrBefore } from '@/data/timeline/frameIndex';
import type { Vec3 } from '@/lib/vec';

export interface LidarScan {
  /** Time of the frame that carried the scan. */
  t: number;
  /** Ray origin (world). */
  origin: Vec3;
  /** World points of the returns. */
  hits: Vec3[];
  /** Rays without a return, as unit headings (world, radians). */
  misses: number[];
}

export function scanPoints(robot: RobotState, spec: LidarSpec, t: number): LidarScan | null {
  const ranges = robot.lidar;
  if (!ranges || ranges.length === 0) return null;
  const step = (spec.lidarAngleStepDeg * Math.PI) / 180;
  const ahead = spec.lidarMountXM ?? 0;
  const x = robot.position[0] + Math.cos(robot.yawRad) * ahead;
  const y = robot.position[1] + Math.sin(robot.yawRad) * ahead;
  const z = spec.lidarMountHeightM;
  const hits: Vec3[] = [];
  const misses: number[] = [];
  ranges.forEach((mm, i) => {
    const a = robot.yawRad + i * step;
    if (mm <= 0) {
      misses.push(a);
      return;
    }
    const r = mm / 1000;
    hits.push([x + Math.cos(a) * r, y + Math.sin(a) * r, z]);
  });
  return { t, origin: [x, y, z], hits, misses };
}

/** Frames that carry a scan, ascending (scans arrive about once per second). */
export function scanFrames(frames: readonly WorldFrame[]): WorldFrame[] {
  return frames.filter((f) => (f.robot.lidar?.length ?? 0) > 0);
}

/** The newest scan at or before t, if it is no older than `maxAgeS`. */
export function latestScan(
  scans: readonly WorldFrame[],
  spec: LidarSpec,
  t: number,
  maxAgeS = 2,
): LidarScan | null {
  const frame = scans[indexAtOrBefore(scans, t)];
  if (!frame || t - frame.t > maxAgeS) return null;
  return scanPoints(frame.robot, spec, frame.t);
}
