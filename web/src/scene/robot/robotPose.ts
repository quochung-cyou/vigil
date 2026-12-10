/**
 * What the robot model needs each frame. The twin builds it from
 * RobotState; the hardware page animates its own. Read inside useFrame.
 */
import type { LightMode, RobotState } from '@/data/contract';
import type { Vec2 } from '@/lib/vec';

export interface RobotPose {
  /** Centre of the round base on the floor plan. */
  position: Vec2;
  yawRad: number;
  /** Neck extension above the base top, metres. */
  neckM: number;
  /** Head pitch, radians (negative looks down). */
  headPitchRad: number;
  light: LightMode;
  shutterOpen: boolean;
}

/** Called every frame; null hides the robot. */
export type RobotPoseSource = () => RobotPose | null;

/** A number that may be animated by the caller (read every frame). */
export type Scalar = number | (() => number);

export function readScalar(value: Scalar | undefined, fallback = 0): number {
  if (value === undefined) return fallback;
  return typeof value === 'function' ? value() : value;
}

export function poseFromState(state: RobotState): RobotPose {
  return {
    position: state.position,
    yawRad: state.yawRad,
    neckM: state.neckM,
    headPitchRad: state.headPitchRad,
    light: state.light,
    shutterOpen: state.shutterOpen,
  };
}
