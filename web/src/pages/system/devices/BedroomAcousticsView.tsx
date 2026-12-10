/**
 * The bedroom's audio paths in 3D (direct sound and first-order reflections), a path selector,
 * the path's STI and its strongest reflections. Self-contained: loads its own data.
 */
import { memo, useEffect, useState } from 'react';
import { OrbitControls } from '@react-three/drei';
import { useThree } from '@react-three/fiber';
import { Legend } from '@/charts/Legend';
import { seriesColor, type SeriesSlot } from '@/charts/series';
import { useDevicesEvidence } from '@/data/devices/devicesStore';
import { BedroomRaysScene } from '@/scene/devices/BedroomRaysScene';
import { DemandFrames } from '@/scene/devices/DemandFrames';
import { SceneCanvas } from '@/scene/SceneCanvas';
import { SegmentedControl } from '@/ui/SegmentedControl';
import styles from './devices.module.css';

const Scene = memo(BedroomRaysScene);

function RoomCamera({ span }: { span: number }) {
  const camera = useThree((s) => s.camera);
  const invalidate = useThree((s) => s.invalidate);
  useEffect(() => {
    // From the north-east, broadside to the corner-to-bed ray [D]: from the south-east the
    // camera looked straight down that ray and foreshortened it to a few pixels.
    camera.position.set(span * 0.7, span * 0.75, -span * 1.05);
    camera.lookAt(0, 1, 0);
    invalidate(); // on demand: the moved camera needs a frame
  }, [camera, span, invalidate]);
  return <OrbitControls target={[0, 1, 0]} enableDamping makeDefault />;
}

const SURFACE: Record<string, string> = {
  x0: 'west wall',
  x1: 'east wall',
  y0: 'south wall',
  y1: 'north wall',
  floor: 'floor',
  ceiling: 'ceiling',
};

export function BedroomAcousticsView() {
  const { status, error, evidence } = useDevicesEvidence();
  const [selected, setSelected] = useState(0);
  const [onStage, setOnStage] = useState(false);
  if (status === 'error')
    return (
      <p className={styles.caption}>The bedroom acoustics could not be loaded: {error?.message}</p>
    );
  if (!evidence) return null;
  const a = evidence.acoustics;
  const path = a.paths[selected];
  if (!path) return null;
  const strongest = [...path.firstOrder].sort((x, y) => y.levelDb - x.levelDb).slice(0, 3);
  const span = Math.max(...a.sizeM);
  return (
    <div className={styles.view}>
      <div className={styles.toolbar}>
        <SegmentedControl
          options={a.paths.map((p, i) => ({
            value: i,
            label: i === 0 ? 'Room node → bed' : 'Robot → floor',
            ariaLabel: p.label,
          }))}
          value={selected}
          onChange={setSelected}
          label="Audio path"
          size="sm"
        />
        <Legend
          items={a.paths.map((p, k) => ({
            label: p.label,
            color: seriesColor(((k % 3) + 1) as SeriesSlot),
            mark: 'line' as const,
            width: 3,
          }))}
        />
      </div>
      <div
        className={styles.stage}
        onPointerEnter={() => setOnStage(true)}
        onPointerLeave={() => setOnStage(false)}
      >
        <SceneCanvas
          label="Bedroom audio paths: direct sound and first-order reflections"
          shadows={false}
          frameloop="demand"
          whenVisible
        >
          <DemandFrames active={onStage} selection={selected} />
          <RoomCamera span={span} />
          <Scene acoustics={a} selected={selected} />
        </SceneCanvas>
      </div>
      <div className={styles.readout}>
        STI {path.stiWideband.toFixed(2)} wideband, {path.stiG711.toFixed(2)} through G.711 ·{' '}
        {path.distanceM.toFixed(2)} m direct
      </div>
      <ul className={styles.reflections} aria-label="Strongest first-order reflections at 1 kHz">
        {strongest.map((r) => (
          <li key={r.surface}>
            <span>{SURFACE[r.surface] ?? r.surface}</span>
            <span>
              +{r.delayMs.toFixed(1)} ms · {r.levelDb.toFixed(1)} dB
            </span>
          </li>
        ))}
      </ul>
      <p className={styles.caption}>
        Sphere: speaker; ring: listener. Thick line: direct sound; thin lines: the six first-order
        reflections, brighter when louder (level relative to the direct sound at 1 kHz).
        Image-source method, PTB-measured absorption. STI by the IEC 60268-16 indirect (MTF) method,
        no masking terms.
      </p>
    </div>
  );
}
