/**
 * The resident view's 3D, for both lenses: the shared apartment scene
 * (every room, the people, the robot, the layers), framed in the free area
 * the page's panels leave (stage kit insets), with the day's ring, pins,
 * sun and walked-heat floor around it when the day file was assembled from
 * this very recording (`dayOfRun`). The day's clock is the view's playback.
 */
import { useMemo } from 'react';
import type { DayRecording } from '@/data/contract';
import type { CameraPreset, SceneLayer } from '@/data/store/viewStore';
import type { DayOfRun } from '@/data/day/dayOfRun';
import { DAY_S, daylight } from '@/data/day/daySelectors';
import { useDayStore } from '@/data/day/dayStore';
import { useDayClockFollowsPlayback } from '@/data/day/useDayClockFollowsPlayback';
import { useFeedStore } from '@/data/store/feedStore';
import { DayDial } from '@/scene/day/DayDial';
import { dialGeometry } from '@/scene/day/dialGeometry';
import { ApartmentScene } from '@/scene/stage/ApartmentScene';

/** Daylight at the day clock's time of day (the evening before lights like any evening). */
const dayDaylight = () => {
  const c = useDayStore.getState().clockS;
  return daylight(((c % DAY_S) + DAY_S) % DAY_S);
};

export interface ResidentSceneProps {
  label: string;
  /** The day of this recording, when the day file was assembled from it. */
  run: { day: DayRecording; of: DayOfRun } | null;
  /** This lens's layer overrides (the family lens turns the product overlays off). */
  layers?: Partial<Record<SceneLayer, boolean>>;
  preset?: CameraPreset;
  interactive?: boolean;
  autoOrbit?: boolean;
}

export function ResidentScene({ label, run, layers, preset, interactive, autoOrbit }: ResidentSceneProps) {
  const layout = useFeedStore((s) => s.world?.layout ?? null);
  const onPick = useDayClockFollowsPlayback(run?.of.startClockS ?? null);
  const framePoints = useMemo(
    () => (layout && run ? dialGeometry(layout).framePoints : undefined),
    [layout, run],
  );
  return (
    <ApartmentScene
      label={label}
      preset={preset}
      interactive={interactive}
      autoOrbit={autoOrbit}
      layers={layers}
      daylight={run ? dayDaylight : undefined}
      framePoints={framePoints}
    >
      {run && layout ? (
        <DayDial day={run.day} resident={run.of.resident} layout={layout} onPick={onPick} />
      ) : null}
    </ApartmentScene>
  );
}
