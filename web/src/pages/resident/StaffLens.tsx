/**
 * The resident view for care staff: the whole apartment in 3D with the
 * apartment scene's layers (lean by default; ViewControls toggles them and
 * picks the camera, including the robot's and the ceiling camera's), the
 * live state, the camera views, breathing (estimate, error band, truth),
 * the resident's events, the day's summary when the day file is this run's,
 * and Detected vs Truth along the bottom.
 */
import { useMemo } from 'react';
import type { ResidentInfo, WingApartment } from '@/data/contract';
import { AlarmFeed } from '@/dashboard/alarms/AlarmFeed';
import { LiveStatePanel } from '@/dashboard/apartment/LiveStatePanel';
import { SceneLegend } from '@/dashboard/apartment/SceneLegend';
import { SensorPovPanel } from '@/dashboard/apartment/pov/SensorPovPanel';
import { ViewControls } from '@/dashboard/apartment/ViewControls';
import { DaySummaryPanel } from '@/dashboard/day/DaySummaryPanel';
import { StateTimeline } from '@/dashboard/timeline/StateTimeline';
import { VitalsPanel } from '@/dashboard/vitals/VitalsPanel';
import { useAttributeReady } from '@/ui/hooks/useAttributeReady';
import { Panel } from '@/ui/Panel';
import { StageLayout } from '../StageLayout';
import { LensToggle } from './LensToggle';
import { useOpenAtFirstEvent } from './openAtFirstEvent';
import { ResidentHeader } from './ResidentHeader';
import { ResidentScene, type ResidentSceneProps } from './ResidentScene';
import { SimulationNotes } from './SimulationNotes';
import styles from './ResidentPage.module.css';

export interface StaffLensProps {
  resident: ResidentInfo;
  apartment: WingApartment;
  run: ResidentSceneProps['run'];
}

export function StaffLens({ resident, apartment, run }: StaffLensProps) {
  const [sceneRef, sceneReady] = useAttributeReady<HTMLDivElement>('data-scene-ready');
  useOpenAtFirstEvent(resident.id);
  // The canvas keeps its element while the panels re-render.
  const scene = useMemo(
    () => (
      <div ref={sceneRef} className={styles.scene}>
        <ResidentScene
          label={`${resident.displayName}'s apartment, every room, at the playback time`}
          run={run}
          interactive
        />
      </div>
    ),
    [sceneRef, resident.displayName, run],
  );
  return (
    <StageLayout
      ready={sceneReady}
      scene={scene}
      topLeft={
        <div className={styles.top}>
          <ResidentHeader resident={resident} roomName={apartment.name} />
          <div className={styles.chips}>
            <LensToggle lens="staff" />
            {run ? (
              <SimulationNotes notes={run.day.meta.physicsNotes} />
            ) : (
              <span className={styles.note}>No 24-hour day assembled from this recording yet</span>
            )}
          </div>
        </div>
      }
      topRight={
        <div className={styles.controls}>
          {/* ViewControls carries the body style (mesh or points) itself. */}
          <ViewControls />
        </div>
      }
      left={<SceneLegend />}
      right={
        <>
          <LiveStatePanel />
          <SensorPovPanel />
          <Panel label="Breathing">
            <VitalsPanel residentId={resident.id} chartHeight={150} />
          </Panel>
          <Panel title="Events">
            <AlarmFeed residentId={resident.id} compact limit={6} />
          </Panel>
          {run ? <DaySummaryPanel day={run.day} resident={run.of.resident} /> : null}
        </>
      }
      bottomLeft={
        <div className={styles.timeline}>
          <Panel label="Detected vs truth">
            <StateTimeline residentId={resident.id} />
          </Panel>
        </div>
      }
    />
  );
}
