import type { Room, SensorSpec } from '@/data/contract';
import { isRobotSensor } from '@/data/store/selectors';
import { CeilingNode } from './CeilingNode';
import { RadarBeam } from './RadarBeam';
import { SensorFrustum } from './SensorFrustum';

/** Room-mounted sensors: their housings, camera frustums and radar beams. */
export function FixedSensors({
  sensors,
  rooms,
}: {
  sensors: readonly SensorSpec[];
  rooms: readonly Room[];
}) {
  return (
    <group>
      {sensors
        .filter((s) => !isRobotSensor(s))
        .map((s) => (
          <group key={s.id}>
            <CeilingNode sensor={s} />
            {s.kind === 'CeilingCamera' ? <SensorFrustum sensor={s} rooms={rooms} /> : null}
            {s.kind === 'Radar60GHz' ? <RadarBeam sensor={s} /> : null}
          </group>
        ))}
    </group>
  );
}
