import type { MutableRefObject } from 'react';
import type { ExplodeOffsets } from './explode';
import type { RobotDimensions } from './robotDimensions';
import type { RobotPose } from './robotPose';

/** Everything the robot parts read each frame, computed once by <Robot>. */
export interface RobotFrameState {
  pose: RobotPose | null;
  offsets: ExplodeOffsets;
  /** Seconds since the model mounted (for light animation). */
  elapsed: number;
}

export type RobotFrameRef = MutableRefObject<RobotFrameState>;

/** Props shared by every robot part component. */
export interface RobotPartProps {
  dims: RobotDimensions;
  frame: RobotFrameRef;
  labels: boolean;
}

/** Runs before the parts' own useFrame callbacks (which use the default priority 0). */
export const ROBOT_FRAME_PRIORITY = -1;
