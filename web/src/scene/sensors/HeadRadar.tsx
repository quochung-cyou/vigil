import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import type { Group } from 'three';
import type { RobotMode, SensorSpec } from '@/data/contract';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { RadarBeam } from './RadarBeam';

/** Modes in which the robot points its head radar at the resident (breathing check). */
const SENSING: ReadonlySet<RobotMode> = new Set<RobotMode>(['Responding', 'AtBedside']);

/** The robot's head radar lobe, shown only while it is checking the resident. */
export function HeadRadar({ sensor }: { sensor: SensorSpec }) {
  const frame = useSceneFrame();
  const group = useRef<Group>(null);
  useFrame(() => {
    const robot = frame.current?.robot;
    if (group.current) group.current.visible = robot ? SENSING.has(robot.mode) : false;
  });
  return (
    <group ref={group} visible={false}>
      <RadarBeam sensor={sensor} relative />
    </group>
  );
}
