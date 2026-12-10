import { useMemo } from 'react';
import { FeedGate } from '@/app/FeedGate';
import { PageLoading } from '@/app/PageLoading';
import { useReadyWorld } from '@/app/useReadyWorld';
import { useCeilingRadar, type CeilingRadar } from '@/data/radar/ceilingRadar';
import { useBreathingFor } from '@/data/store/derivedHooks';
import { useFeedStore } from '@/data/store/feedStore';
import { useFocusResidentId, usePlaybackTime } from '@/data/store/hooks';
import { RadarScene } from '@/scene/physics/RadarScene';
import { EmptyState } from '@/ui/EmptyState';
import { useAttributeReady } from '@/ui/hooks/useAttributeReady';
import { Panel } from '@/ui/Panel';
import { ErrorChart } from './physics/ErrorChart';
import { PhysicsNoteChips } from './physics/PhysicsNoteChips';
import { RadarStats } from './physics/RadarStats';
import { stateFromFrames } from './physics/radarSources';
import { SceneKey } from './physics/SceneKey';
import { SnrScatter } from './physics/SnrScatter';
import { SpectrumPanel } from './physics/SpectrumPanel';
import { WavefrontInset } from './physics/WavefrontInset';
import { StageLayout } from './StageLayout';
import styles from './physics/PhysicsPage.module.css';

function PhysicsContent({ radar }: { radar: CeilingRadar }) {
  const world = useReadyWorld();
  const residentId = useFocusResidentId() ?? world.residents[0]?.id ?? '';
  const samples = useBreathingFor(residentId);
  const range = useFeedStore((s) => s.range);
  const feed = useFeedStore((s) => s.feed);
  const stateAt = useMemo(
    () => stateFromFrames(feed?.frames ?? [], residentId),
    // `range` changes whenever the frames a feed holds change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [feed, residentId, range],
  );
  const now = usePlaybackTime(0.5);
  const [sceneRef, sceneReady] = useAttributeReady<HTMLDivElement>('data-scene-ready');
  const start = world.meta.startClockS;
  const traces = world.radarTraces ?? [];

  return (
    <StageLayout
      ready={sceneReady}
      scene={
        <div ref={sceneRef} className={styles.scene}>
          <RadarScene
            world={world}
            radar={radar}
            residentId={residentId}
          />
        </div>
      }
      topRight={<SceneKey radar={radar} />}
      left={
        <>
          <Panel title="What is simulated">
            <PhysicsNoteChips notes={world.meta.physicsNotes} />
          </Panel>
          {traces.length ? (
            <Panel label="Breathing spectrum">
              <SpectrumPanel traces={traces} samples={samples} startClockS={start} now={now} />
            </Panel>
          ) : null}
          <Panel label="Estimate error">
            <ErrorChart samples={samples} range={range} startClockS={start} now={now} />
          </Panel>
        </>
      }
      right={
        <>
          <Panel title="Radar accuracy">
            <RadarStats samples={samples} stateAt={stateAt} startClockS={start} />
          </Panel>
          <Panel label="Signal against distance">
            <SnrScatter samples={samples} startClockS={start} />
          </Panel>
          <Panel label="The carrier at the chest, magnified">
            <WavefrontInset radar={radar} />
          </Panel>
        </>
      }
    />
  );
}

function PhysicsWithRadar() {
  const { status, error, radar } = useCeilingRadar();
  if (status === 'error') {
    return (
      <EmptyState title="The radar configuration could not be loaded" code={error?.message}>
        Publish it with python3 tools/web_evidence/sync.py.
      </EmptyState>
    );
  }
  if (!radar) return <PageLoading label="Loading the radar configuration" />;
  return <PhysicsContent radar={radar} />;
}

/** Inside the radar: the beam on the chest in 3D, to scale, its spectrum, and how well it tracks the truth. */
export function PhysicsPage() {
  return (
    <FeedGate>
      <PhysicsWithRadar />
    </FeedGate>
  );
}
