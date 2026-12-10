import { useState } from 'react';
import { Panel } from '@/ui/Panel';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { CameraPov } from './CameraPov';
import { LidarPov } from './LidarPov';
import { RadarPov } from './RadarPov';
import { RobotPov } from './RobotPov';

type Pov = 'camera' | 'robot' | 'lidar' | 'radar';

/** Sensor points of view: what the ceiling camera, the robot's cameras and LiDAR, and the radar see. */
export function SensorPovPanel() {
  const [pov, setPov] = useState<Pov>('camera');
  return (
    <Panel
      title="Sensor view"
      aside={
        <SegmentedControl<Pov>
          size="sm"
          label="Sensor"
          value={pov}
          onChange={setPov}
          options={[
            { value: 'camera', label: 'Camera' },
            { value: 'robot', label: 'Robot' },
            { value: 'lidar', label: 'LiDAR' },
            { value: 'radar', label: 'Radar' },
          ]}
        />
      }
    >
      {pov === 'camera' ? (
        <CameraPov />
      ) : pov === 'robot' ? (
        <RobotPov />
      ) : pov === 'lidar' ? (
        <LidarPov />
      ) : (
        <RadarPov />
      )}
    </Panel>
  );
}
