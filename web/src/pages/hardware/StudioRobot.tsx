import { useMemo } from 'react';
import type { LightMode, RobotGeometry, RobotSpec, SensorSpec } from '@/data/contract';
import { SENSOR_KIND_LABEL } from '@/dashboard/hardware/bom';
import { Robot } from '@/scene/robot/Robot';
import { robotDimensions } from '@/scene/robot/robotDimensions';
import type { RobotPose } from '@/scene/robot/robotPose';
import { BodySensors, HeadSensors } from '@/scene/robot/RobotSensorMarkers';
import { useDampedValue } from './useDampedValue';

export interface StudioRobotProps {
  spec: RobotSpec;
  geometry: RobotGeometry;
  sensors: readonly SensorSpec[];
  exploded: boolean;
  light: LightMode;
  neckM: number;
  shutterOpen: boolean;
  /** Sensor markers and part labels; off while the CAD draws the robot (its labels are the CAD parts'). */
  markers?: boolean;
}

const labelFor = (s: SensorSpec) => SENSOR_KIND_LABEL[s.kind];

/** The robot on the pedestal: explode and neck ease toward the chosen values. */
export function StudioRobot({
  spec,
  geometry,
  sensors,
  exploded,
  light,
  neckM,
  shutterOpen,
  markers = true,
}: StudioRobotProps) {
  const dims = useMemo(() => robotDimensions(geometry), [geometry]);
  const explode = useDampedValue(exploded ? 1 : 0, 2.6, 0);
  const neck = useDampedValue(neckM, 3);
  // Read by the model every frame; plain closures (the refs are read at frame time, not render).
  const pose = (): RobotPose => ({
    position: [0, 0],
    yawRad: 0,
    neckM: neck.current,
    headPitchRad: 0,
    light,
    shutterOpen,
  });
  const readExplode = () => explode.current;
  return (
    <Robot
      spec={spec}
      pose={pose}
      explode={readExplode}
      labels={exploded && markers}
      bodyChildren={
        <group visible={markers}>
          <BodySensors
            dims={dims}
            sensors={sensors}
            labels={exploded && markers}
            labelFor={labelFor}
          />
        </group>
      }
      headChildren={
        <group visible={markers}>
          <HeadSensors
            dims={dims}
            sensors={sensors}
            labels={exploded && markers}
            labelFor={labelFor}
          />
        </group>
      }
    />
  );
}
