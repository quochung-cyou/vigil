/**
 * The resident view for a family member: a lens of the same view, not a
 * second page (docs/SITE_MAP.md). The same apartment, calm and
 * privacy-reduced: no camera views, AI boxes, sensor cones, clouds, zones,
 * labels or alarms. The 3D holds still at the end of the night, where the
 * resident is back in bed, so it never plays a fall under a calm greeting
 * (visual audit 13). The greeting and the night ribbon come from the day
 * file only when it was assembled from this recording (one run, one clock).
 */
import { useEffect, useMemo, type ReactNode } from 'react';
import type { ResidentInfo } from '@/data/contract';
import { playbackTimeOf } from '@/data/day/useDayClockFollowsPlayback';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { FamilyNightPanel } from '@/dashboard/family/FamilyNightPanel';
import { nightWindow } from '@/dashboard/family/familyNight';
import { useAttributeReady } from '@/ui/hooks/useAttributeReady';
import { StageLayout } from '../../StageLayout';
import { LensToggle } from '../LensToggle';
import { ResidentScene, type ResidentSceneProps } from '../ResidentScene';
import { FamilyGreeting } from './FamilyGreeting';
import { useFamilySummary } from './useFamilySummary';
import styles from '../ResidentPage.module.css';

/** What a relative sees: the apartment and the people, nothing the product overlays. */
const FAMILY_LAYERS = {
  detections: false,
  sensors: false,
  zones: false,
  path: false,
  labels: false,
  alarms: false,
  clouds: false,
} as const;

type Run = NonNullable<ResidentSceneProps['run']>;

/** The playback time where the night ends: the summary's window end on this run, else the recording's end. */
function useHoldAtNightEnd(run: Run | null): void {
  const rangeEnd = useFeedStore((s) => s.range.end);
  const at = run
    ? Math.min(rangeEnd, playbackTimeOf(run.of.startClockS, nightWindow(run.of.resident).endS))
    : rangeEnd;
  useEffect(() => {
    const playback = usePlaybackStore.getState();
    playback.pause();
    playback.seek(at);
  }, [at]);
}

/** The greeting and the night ribbon of this run's day, around the scene. */
function WithNight({
  resident,
  run,
  scene,
  ready,
}: {
  resident: ResidentInfo;
  run: Run;
  scene: ReactNode;
  ready: boolean;
}) {
  const period = useFamilySummary(run.day, run.of.resident);
  return (
    <StageLayout
      ready={ready}
      scene={scene}
      topLeft={
        <div className={styles.top}>
          <FamilyGreeting resident={resident} period={period} />
          <LensToggle lens="family" />
        </div>
      }
      left={<FamilyNightPanel day={run.day} resident={run.of.resident} summary={period.summary} />}
    />
  );
}

export function FamilyLens({ resident, run }: { resident: ResidentInfo; run: Run | null }) {
  const [sceneRef, sceneReady] = useAttributeReady<HTMLDivElement>('data-scene-ready');
  useHoldAtNightEnd(run);
  // The canvas keeps its element while the panels re-render.
  const scene = useMemo(
    () => (
      <div ref={sceneRef} className={styles.scene}>
        <ResidentScene
          label={`${resident.displayName}'s apartment`}
          run={run}
          layers={FAMILY_LAYERS}
          preset="overview"
          autoOrbit
        />
      </div>
    ),
    [sceneRef, resident.displayName, run],
  );
  if (run) return <WithNight resident={resident} run={run} scene={scene} ready={sceneReady} />;
  return (
    <StageLayout
      ready={sceneReady}
      scene={scene}
      topLeft={
        <div className={styles.top}>
          <LensToggle lens="family" />
          <span className={styles.note}>
            {resident.displayName}&rsquo;s night summary is not ready for this recording yet
          </span>
        </div>
      }
    />
  );
}
