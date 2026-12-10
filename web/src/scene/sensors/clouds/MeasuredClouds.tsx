/**
 * What the depth sensors measured, in the 3D views: every ready cloud of
 * the recording (scene/sensors/clouds/cloudStore), at the playback time.
 * Shown with the "Measured point clouds" layer, and always in the sensor
 * view, where it is all there is. Mounted for the session once loaded;
 * switching only toggles the group's visibility.
 *
 * <SimulatedWorld> wraps everything simulated (architecture, people,
 * robot, overlays): hidden in the sensor view, so only the measurement is
 * on screen and orbiting away from the sensor shows where it could not see.
 */
import type { ReactNode } from 'react';
import { useViewStore } from '@/data/store/viewStore';
import type { CloudColors } from './cloudStyle';
import { SensorCloud } from './SensorCloud';
import { useMeasuredOnly, useSensorClouds } from './useSensorClouds';

export function MeasuredClouds({ colors = 'depth' }: { colors?: CloudColors }) {
  const clouds = useSensorClouds();
  const layerOn = useViewStore((s) => s.layers.clouds);
  const measuredOnly = useMeasuredOnly();
  if (clouds.length === 0) return null;
  return (
    <group visible={layerOn || measuredOnly}>
      {clouds.map(({ sensor, cloud }) => (
        <SensorCloud key={sensor.id} cloud={cloud} colors={colors} />
      ))}
    </group>
  );
}

export function SimulatedWorld({ children }: { children: ReactNode }) {
  const measuredOnly = useMeasuredOnly();
  return <group visible={!measuredOnly}>{children}</group>;
}
