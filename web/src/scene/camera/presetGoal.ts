/**
 * Camera goals for the presets: what to frame (world points) for the
 * overview, the bedside and the robot. Pure, so the rig only animates.
 */
import type { Layout } from '@/data/contract';
import type { CameraPreset } from '@/data/store/viewStore';
import type { Vec2, Vec3 } from '@/lib/vec';
import { boxCorners, layoutCorners } from './cameraMath';

/** Half-size and height of the box framed around the bed and the robot, metres. */
export const BEDSIDE_HALF_M = 1.9;
export const BEDSIDE_HEIGHT_M = 1.4;
export const FOLLOW_HALF_M = 1.6;
export const FOLLOW_HEIGHT_M = 1.2;

export function bedCenter(layout: Layout): Vec2 | null {
  return layout.furniture.find((f) => f.kind === 'Bed')?.position ?? null;
}

/**
 * World points the preset must keep in view; `robot` is the robot's floor
 * position. The 'camera' and 'sensor' presets' goal is the sensor pose
 * (useSensorView), not a framing; their entry is the overview, for completeness.
 */
export function presetFrame(layout: Layout, preset: CameraPreset, robot: Vec2 | null): Vec3[] {
  switch (preset) {
    case 'overview':
      return layoutCorners(layout);
    case 'bedside': {
      const bed = bedCenter(layout);
      return bed ? boxCorners(bed, BEDSIDE_HALF_M, BEDSIDE_HEIGHT_M) : layoutCorners(layout);
    }
    case 'robot-follow':
      return robot ? boxCorners(robot, FOLLOW_HALF_M, FOLLOW_HEIGHT_M) : layoutCorners(layout);
    case 'camera':
    case 'sensor':
      return layoutCorners(layout);
  }
}
