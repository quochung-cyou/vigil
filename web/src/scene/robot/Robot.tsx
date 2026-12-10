/**
 * The care robot, drawn to scale from the hardware export's geometry
 * (vigil-hw, the same design the simulator, URDF and MJCF use). The
 * recording's RobotSpec is checked against it: a recording made from
 * another design is reported, never silently redrawn. Pose, neck, head
 * pitch, shutter and light come from `pose()` every frame; nothing here
 * re-renders React per frame.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef, type ReactNode } from 'react';
import type { Group } from 'three';
import type { RobotSpec } from '@/data/contract';
import { specMismatches } from '@/data/hardware/hardwareExport';
import { useRobotGeometry } from '@/data/hardware/hardwareStore';
import { toScene, yawToScene } from '@/scene/coords';
import { explodeOffsets } from './explode';
import { LightRing } from './LightRing';
import { RobotBase } from './RobotBase';
import { ROBOT_FRAME_PRIORITY, type RobotFrameState } from './robotFrame';
import { robotDimensions, type RobotDimensions } from './robotDimensions';
import { RobotHead } from './RobotHead';
import { RobotNeck } from './RobotNeck';
import { readScalar, type RobotPoseSource, type Scalar } from './robotPose';

export interface RobotProps {
  spec: RobotSpec;
  pose: RobotPoseSource;
  /** Exploded view, 0 (assembled) … 1; a function is read every frame. */
  explode?: Scalar;
  /** Parts label themselves (exploded / hardware views). */
  labels?: boolean;
  /** Rendered in the body frame: origin at the base centre on the floor, turning with the robot. */
  bodyChildren?: ReactNode;
  /** Rendered at the head centre, pitched with the head; scene-local +x is the gaze direction. */
  headChildren?: ReactNode;
}

const reported = new Set<string>();

export function Robot(props: RobotProps) {
  const geometry = useRobotGeometry();
  const dims = useMemo(() => (geometry ? robotDimensions(geometry) : null), [geometry]);
  useEffect(() => {
    if (!geometry) return;
    const diff = specMismatches(props.spec, geometry);
    const key = diff.join('; ');
    if (diff.length > 0 && !reported.has(key)) {
      reported.add(key);
      console.error(`Recording robot spec differs from the hardware design: ${key}`);
    }
  }, [geometry, props.spec]);
  return dims ? <RobotModel {...props} dims={dims} /> : null;
}

function RobotModel({
  dims,
  pose,
  explode,
  labels = false,
  bodyChildren,
  headChildren,
}: RobotProps & { dims: RobotDimensions }) {
  const root = useRef<Group>(null);
  const frame = useRef<RobotFrameState>({
    pose: null,
    offsets: explodeOffsets(dims, 0),
    elapsed: 0,
  });

  useFrame((_, dt) => {
    const state = frame.current;
    state.pose = pose();
    state.offsets = explodeOffsets(dims, readScalar(explode));
    state.elapsed += Math.min(dt, 0.1);
    const group = root.current;
    if (!group) return;
    group.visible = state.pose !== null;
    if (!state.pose) return;
    group.position.set(...toScene(state.pose.position, 0));
    group.rotation.y = yawToScene(state.pose.yawRad);
  }, ROBOT_FRAME_PRIORITY);

  return (
    <group ref={root} visible={false}>
      <RobotBase dims={dims} frame={frame} labels={labels} />
      <LightRing dims={dims} frame={frame} labels={labels} />
      <RobotNeck dims={dims} frame={frame} labels={labels} />
      <RobotHead dims={dims} frame={frame} labels={labels}>
        {headChildren}
      </RobotHead>
      {bodyChildren}
    </group>
  );
}
