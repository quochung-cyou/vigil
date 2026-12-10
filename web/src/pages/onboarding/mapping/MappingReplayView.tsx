/**
 * One apartment as its robot mapped it, in 3D, for the onboarding steps
 * "The robot maps each apartment" and "Check the map".
 *
 * With the robot's run (its replay): the robot drives its own path, the
 * LiDAR and depth points accumulate, the TSDF surface grows, the rooms are
 * named when the run ends, and each object turns from its points into the
 * furniture model of its kind at its measured pose and size; unsure ones
 * are amber. With the map alone (a draft reaches the cloud before its
 * replay) the same scene shows the final state at once.
 *
 * Everything comes from the robot's own map (vigil-sitemap/1) and run
 * (vigil-mapreplay/2): the run's payload and mesh are checked against their
 * sha256 before anything is shown. Nothing is read from an authored layout.
 */
import { useFrame } from '@react-three/fiber';
import { useCallback, useMemo, useRef, useState } from 'react';
import type { FurnitureKind, RegisteredSensor, SiteMap } from '@/data/contract';
import { LabelLayer } from '@/scene/labels/LabelLayer';
import { MappedObjects, MappedRooms } from '@/scene/mapping/MappedObjects';
import { SensorCoverage } from '@/scene/sensors/SensorCoverage';
import { MappingScene, STRUCTURE_REVEAL_S } from '@/scene/mapping/MappingScene';
import { clockText, PlaybackClock } from '@/scene/mapping/playbackClock';
import { SceneCanvas } from '@/scene/SceneCanvas';
import type { MappingRun } from './mappingRun';
import styles from './MappingReplayView.module.css';

export interface MappingReplayViewProps {
  map: SiteMap;
  /** The robot's run, when it has sent it; null: the map alone, at its final state. */
  run: MappingRun | null;
  /** Staff answers by furniture id (a kind, or null: not furniture). */
  answers?: ReadonlyMap<string, FurnitureKind | null>;
  /** Staff's room names by room id. */
  roomNames?: ReadonlyMap<string, string>;
  selected?: string | null;
  onSelect?: (id: string) => void;
  /** The apartment's registered sensors in this map's frame (`MapVersionView.sensors`): their coverage is drawn. */
  sensors?: readonly RegisteredSensor[];
  /** Says what the view shows, for assistive technology. */
  label: string;
}

const SPEEDS = [2, 4, 8, 16, 32];
/** A 10 min run in under a minute [D]. */
const DEFAULT_SPEED = 16;

/** Advances the playback clock every frame; `onSecond` when the shown second changes. */
function ClockDriver({ clock, onSecond }: { clock: PlaybackClock; onSecond: (t: number) => void }) {
  useFrame((_, dt) => {
    if (clock.step(dt)) onSecond(clock.current);
  });
  return null;
}

export function MappingReplayView({
  map,
  run,
  answers,
  roomNames,
  selected,
  onSelect,
  sensors,
  label,
}: MappingReplayViewProps) {
  const clock = useMemo(() => {
    if (!run) return null;
    const c = new PlaybackClock(run.data.manifest.durationS + STRUCTURE_REVEAL_S);
    c.setSpeed(DEFAULT_SPEED);
    return c;
  }, [run]);
  const replay = useMemo(() => (run && clock ? { data: run.data, clock } : null), [run, clock]);
  const readout = useRef<HTMLSpanElement | null>(null);
  const scrub = useRef<HTMLInputElement | null>(null);
  const [playing, setPlaying] = useState(true);
  const [speed, setSpeed] = useState(DEFAULT_SPEED);
  // The DOM mirrors the clock once per shown second; React does not re-render.
  const onSecond = useCallback((t: number) => {
    const r = readout.current;
    if (r) r.textContent = clockText(t);
    const s = scrub.current;
    if (s && document.activeElement !== s) s.value = String(t);
  }, []);
  return (
    <div className={styles.stage}>
      <SceneCanvas label={label} shadows={false}>
        <LabelLayer>
          <MappingScene
            data={run?.data}
            mesh={run?.mesh ?? undefined}
            map={map}
            clock={clock ?? undefined}
            furnitureBoxes={false}
          >
            <MappedObjects
              map={map}
              replay={replay}
              answers={answers}
              selected={selected}
              onSelect={onSelect}
            />
            <MappedRooms map={map} replay={replay} names={roomNames} />
            {sensors && sensors.length > 0 ? <SensorCoverage map={map} sensors={sensors} /> : null}
          </MappingScene>
        </LabelLayer>
        {clock ? <ClockDriver clock={clock} onSecond={onSecond} /> : null}
      </SceneCanvas>
      {clock ? (
        <div className={styles.controls}>
          <button type="button" onClick={() => setPlaying(clock.toggle())}>
            {playing ? 'Pause' : 'Play'}
          </button>
          <input
            ref={scrub}
            type="range"
            min={0}
            max={clock.end}
            step={0.1}
            defaultValue={0}
            aria-label="Time in the mapping run"
            onInput={(e) => clock.seek(Number((e.target as HTMLInputElement).value))}
          />
          <span ref={readout} className={styles.time}>
            0:00
          </span>
          <select
            aria-label="Playback speed"
            value={speed}
            onChange={(e) => {
              const v = Number(e.target.value);
              clock.setSpeed(v);
              setSpeed(v);
            }}
          >
            {SPEEDS.map((s) => (
              <option key={s} value={s}>
                {s}×
              </option>
            ))}
          </select>
        </div>
      ) : null}
    </div>
  );
}
