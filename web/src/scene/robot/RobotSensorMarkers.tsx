/**
 * Robot-mounted sensors drawn where their SensorSpec says: a dark scan band
 * for the 360° LiDAR, small windows for cameras, a chip on the head for the
 * radar. Use <BodySensors> as Robot bodyChildren and <HeadSensors> as headChildren.
 */
import { RoundedBox } from '@react-three/drei';
import type { SensorSpec } from '@/data/contract';
import { useMaterials } from '@/scene/materials/materialsContext';
import { headSurfacePoint } from './headGeometry';
import { PartLabel } from './PartLabel';
import type { RobotDimensions } from './robotDimensions';
import { bodyMountPoint, isAllRound, isHeadMounted, sensorAzimuth } from './robotSensors';
import { shellRadiusAt } from './shell';

interface MarkersProps {
  dims: RobotDimensions;
  sensors: readonly SensorSpec[];
  labels: boolean;
  /** Short title for a sensor's label (the page owns the wording). */
  labelFor: (sensor: SensorSpec) => string;
}

const BAND_HEIGHT = 0.012;

export function BodySensors({ dims, sensors, labels, labelFor }: MarkersProps) {
  const m = useMaterials();
  return (
    <group>
      {sensors
        .filter((s) => !isHeadMounted(s, dims))
        .map((s) => {
          if (isAllRound(s)) {
            const r = shellRadiusAt(dims, s.mount[2]) + 0.002;
            return (
              <group key={s.id}>
                <mesh position={[0, s.mount[2], 0]} material={m.robotLens}>
                  <cylinderGeometry args={[r, r, BAND_HEIGHT, 72, 1, true]} />
                </mesh>
                <PartLabel
                  at={[0, s.mount[2], r]}
                  title={labelFor(s)}
                  detail={s.part}
                  visible={labels}
                />
              </group>
            );
          }
          const at = bodyMountPoint(s, dims);
          return (
            <group key={s.id} position={at} rotation={[0, sensorAzimuth(s), 0]}>
              <RoundedBox args={[0.012, 0.026, 0.092]} radius={0.005} material={m.robotLens} />
              <PartLabel at={[0.01, 0, 0]} title={labelFor(s)} detail={s.part} visible={labels} />
            </group>
          );
        })}
    </group>
  );
}

export function HeadSensors({ dims, sensors, labels, labelFor }: MarkersProps) {
  const m = useMaterials();
  return (
    <group>
      {sensors
        .filter((s) => isHeadMounted(s, dims))
        .map((s, i) => {
          const elevation = 0.62 + i * 0.25;
          const az = sensorAzimuth(s);
          return (
            <group
              key={s.id}
              position={headSurfacePoint(dims, az, elevation, 1.01)}
              rotation={[0, az, elevation]}
            >
              <RoundedBox args={[0.006, 0.026, 0.026]} radius={0.003} material={m.robotSensor} />
              <PartLabel
                at={[0, 0.01, 0]}
                title={labelFor(s)}
                detail={s.part}
                visible={labels}
              />
            </group>
          );
        })}
    </group>
  );
}
