import { useMemo } from 'react';
import type { BreathingSample, SensorSpec } from '@/data/contract';
import { useRobotGeometry } from '@/data/hardware/hardwareStore';
import { useBreathingFor } from '@/data/store/derivedHooks';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { formatNumber } from '@/lib/format';
import type { Vec3 } from '@/lib/vec';
import { sourceLabel } from '@/dashboard/alarms/severity';
import { StageLabel } from '@/scene/labels/LabelLayer';
import { currentSample, groupBySource, updateInterval } from '@/pages/physics/radarSources';
import { headCenterZ, robotDimensions } from '@/scene/robot/robotDimensions';

export interface RadarLabelsProps {
  sensor: SensorSpec;
  residentId: string;
  /** Where the beam meets the chest, world metres. */
  target: Vec3;
}

/** Which radar and its rate are the label; distance and SNR are its hover caption. */
function title(s: BreathingSample): string {
  return `${sourceLabel(s.source)} · ${formatNumber(s.rateBpm, 1)} /min`;
}

function caption(s: BreathingSample): string {
  return `${formatNumber(s.distanceM, 2)} m · SNR ${formatNumber(s.snrDb, 1)} dB (radar equation)`;
}

/**
 * Stage labels in the scene (RadarScene's LabelLayer places them): the
 * ceiling radar itself; its own latest reading at the chest, only while it
 * is current (ledger D-15: never another radar's reading, never a stale
 * one); and the robot's head-radar reading at the robot's head while that
 * is current.
 */
export function RadarLabels({ sensor, residentId, target }: RadarLabelsProps) {
  const samples = useBreathingFor(residentId);
  const t = usePlaybackTime(0.5);
  const feed = useFeedStore((s) => s.feed);
  const bySource = useMemo(() => groupBySource(samples), [samples]);
  const ceilingSamples = bySource.get(sensor.device) ?? [];
  const ceiling = currentSample(ceilingSamples, sensor.device, t, updateInterval(ceilingSamples));
  const robotSources = [...bySource.keys()].filter((k) => k !== sensor.device);
  const robotReading =
    robotSources
      .map((src) => {
        const list = bySource.get(src) ?? [];
        return currentSample(list, src, t, updateInterval(list));
      })
      .find((s): s is BreathingSample => s !== null) ?? null;
  // The head's height comes from the hardware design export, as the 3D robot's does.
  const geometry = useRobotGeometry();
  const dims = useMemo(() => (geometry ? robotDimensions(geometry) : null), [geometry]);
  const frame = robotReading ? (feed?.frameAt(t) ?? null) : null;
  const mount = sensor.mount;
  // A new point twice a second (the label re-renders with the clock); StageLabel only copies it.
  const head: Vec3 | null =
    frame && dims
      ? [frame.robot.position[0], frame.robot.position[1], headCenterZ(dims, frame.robot.neckM) + 0.18]
      : null;
  return (
    <>
      <StageLabel
        position={mount}
        title={`60 GHz · ${formatNumber(sensor.fovDeg[0], 1)}° beam`}
        caption={sourceLabel(sensor.device)}
        priority={1}
      />
      <StageLabel
        position={target}
        title={ceiling ? title(ceiling) : 'No current ceiling-radar estimate'}
        caption={ceiling ? caption(ceiling) : undefined}
        tone={ceiling ? 'accent' : 'muted'}
        priority={3}
      />
      {robotReading && head ? (
        <StageLabel
          position={head}
          title={title(robotReading)}
          caption={caption(robotReading)}
          tone="accent"
          priority={2}
        />
      ) : null}
    </>
  );
}
