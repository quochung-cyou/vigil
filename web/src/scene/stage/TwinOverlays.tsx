/**
 * Everything drawn on top of the architecture: the robot and its LiDAR,
 * sensors, the people the camera model found (with the detections), zones,
 * the robot's path, alarm pulses and state labels, each behind its layer
 * toggle.
 *
 * Every 3D layer stays mounted for the session; a toggle only switches its
 * group's visibility, so turning a layer on never mounts, allocates or
 * compiles anything. State labels are DOM overlays (no GPU cost) and mount
 * with their layer.
 */
import { memo, useMemo, type ReactNode } from 'react';
import type { StaticWorld } from '@/data/feeds/Feed';
import type { SceneLayer } from '@/data/store/viewStore';
import { AlarmPulses } from '@/scene/overlays/AlarmPulse';
import { PathTrail } from '@/scene/overlays/PathTrail';
import { PerceivedPeople } from '@/scene/overlays/PerceivedPeople';
import { StateLabel } from '@/scene/overlays/StateLabel';
import { Zones } from '@/scene/overlays/Zones';
import { usePeopleRoster } from '@/scene/people/usePeopleRoster';
import { FixedSensors } from '@/scene/sensors/FixedSensors';
import { LidarScan3D } from '@/scene/sensors/LidarScan3D';
import { TwinRobot, type TwinRobotExtras } from './TwinRobot';

export interface TwinOverlaysProps {
  world: StaticWorld;
  layers: Record<SceneLayer, boolean>;
  robot?: TwinRobotExtras;
}

function Layer({ on, children }: { on: boolean; children: ReactNode }) {
  return <group visible={on}>{children}</group>;
}

/** Labels for the people present now (re-renders only when someone enters or leaves). */
function StateLabels() {
  const roster = usePeopleRoster();
  return (
    <>
      {roster.map((p) => (
        <StateLabel key={p.id} id={p.id} role={p.role} />
      ))}
    </>
  );
}

export const TwinOverlays = memo(function TwinOverlays({ world, layers, robot }: TwinOverlaysProps) {
  const residentIds = useMemo(() => world.residents.map((r) => r.id), [world.residents]);
  return (
    <group>
      <TwinRobot world={world} sensors={layers.sensors} {...robot} />
      <Layer on={layers.sensors}>
        <FixedSensors sensors={world.sensors} rooms={world.layout.rooms} />
        {world.lidarSpec ? <LidarScan3D spec={world.lidarSpec} /> : null}
      </Layer>
      <Layer on={layers.detections}>
        <PerceivedPeople />
      </Layer>
      <Layer on={layers.zones}>
        <Zones zones={world.layout.zones} />
      </Layer>
      <Layer on={layers.path}>
        <PathTrail />
      </Layer>
      <Layer on={layers.alarms}>
        <AlarmPulses residentIds={residentIds} />
      </Layer>
      {layers.labels ? <StateLabels /> : null}
    </group>
  );
});
