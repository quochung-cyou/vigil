/**
 * E-Call reach on the wing floor: the full-wave channel as a heat map with a pendant-height
 * selector, a sequential legend and a per-cell readout under the pointer. Each cell is the worse
 * of the receiver's two polarisations and of the interior doors open and closed (the published
 * field's own reduction). Self-contained: loads its own data.
 */
import { memo, useEffect, useMemo, useState } from 'react';
import { OrbitControls } from '@react-three/drei';
import { useThree } from '@react-three/fiber';
import { create } from 'zustand';
import type { Domain } from '@/charts/scale';
import type { EcallField } from '@/data/devices/devicesEvidence';
import { useDevicesEvidence } from '@/data/devices/devicesStore';
import { formatNumber } from '@/lib/format';
import { toScene, type SceneVec3 } from '@/scene/coords';
import { DemandFrames } from '@/scene/devices/DemandFrames';
import { EcallReachScene, WALL_CUT_M, type ReachHover } from '@/scene/devices/EcallReachScene';
import { MARGIN_RAMP, marginDomain, marginTicks } from '@/scene/devices/marginRamp';
import { SceneCanvas } from '@/scene/SceneCanvas';
import { SegmentedControl } from '@/ui/SegmentedControl';
import styles from './devices.module.css';
import {
  heightLabel,
  legendTitle,
  metres,
  reachCaption,
  receiverName,
  weakestMargin,
} from './ecallReachText';

const useHover = create<{ hover: ReachHover | null; set: (h: ReachHover | null) => void }>()(
  (set) => ({
    hover: null,
    set: (hover) => set({ hover }),
  }),
);

const Scene = memo(EcallReachScene);

function ReachCamera({ centre, span }: { centre: SceneVec3; span: number }) {
  const camera = useThree((s) => s.camera);
  const invalidate = useThree((s) => s.invalidate);
  useEffect(() => {
    camera.position.set(centre[0] + span * 0.1, span * 0.72, centre[2] + span * 0.5);
    camera.lookAt(centre[0], centre[1], centre[2]);
    invalidate(); // on demand: the moved camera needs a frame
  }, [camera, centre, span, invalidate]);
  return <OrbitControls target={centre} enableDamping makeDefault maxPolarAngle={Math.PI * 0.46} />;
}

const db = (v: number) => formatNumber(v, 0);

function Readout({ field, heightIndex }: { field: EcallField; heightIndex: number }) {
  const hover = useHover((s) => s.hover);
  const cellCm = formatNumber(field.meta.dxM * 100, 0);
  if (hover)
    return (
      <div className={styles.readout}>
        ({formatNumber(hover.x, 1)}, {formatNumber(hover.y, 1)}) m · {db(hover.marginDb)} dB above
        sensitivity · best receiver: {receiverName(hover.apartment)}
      </div>
    );
  const h = field.meta.heightsM[heightIndex];
  return (
    <div className={styles.readout}>
      Weakest {cellCm} cm cell{h === undefined ? '' : ` at ${metres(h)}`}:{' '}
      {db(weakestMargin(field, heightIndex))} dB above sensitivity{' '}
      <span className={styles.muted}>(point at the floor for any cell)</span>
    </div>
  );
}

function Legend({ title, domain }: { title: string; domain: Domain }) {
  return (
    <div className={styles.legend} aria-label={`Colour scale: ${title}`}>
      <span>{title}</span>
      <div
        className={styles.ramp}
        style={{ background: `linear-gradient(to right, ${MARGIN_RAMP.join(', ')})` }}
      />
      <div className={styles.ticks}>
        {marginTicks(domain).map((t) => (
          <span key={t}>{db(t)}</span>
        ))}
      </div>
    </div>
  );
}

export function EcallReachView() {
  const { status, error, evidence } = useDevicesEvidence();
  const [heightIndex, setHeightIndex] = useState(0);
  const [onStage, setOnStage] = useState(false);
  const setHover = useHover((s) => s.set);
  const field = evidence?.field;
  const frame = useMemo(() => {
    if (!field) return null;
    const { nx, ny, dxM, originM } = field.meta;
    const span = Math.max(nx, ny) * dxM;
    return { centre: toScene([originM[0] + (nx * dxM) / 2, originM[1] + (ny * dxM) / 2]), span };
  }, [field]);
  const domain = useMemo(() => (field ? marginDomain(field.marginDb) : null), [field]);
  if (status === 'error')
    return <p className={styles.caption}>The E-Call field could not be loaded: {error?.message}</p>;
  if (!field || !frame || !domain) return null;
  const options = field.meta.heightsM.map((h, i) => ({
    value: i,
    label: heightLabel(h),
    ariaLabel: `${heightLabel(h)}, ${metres(h)}`,
  }));
  return (
    <div className={styles.view}>
      <div className={styles.toolbar}>
        <SegmentedControl
          options={options}
          value={heightIndex}
          onChange={setHeightIndex}
          label="Pendant height"
          size="sm"
        />
        <Legend title={legendTitle(field.meta)} domain={domain} />
      </div>
      <div
        className={styles.stage}
        onPointerEnter={() => setOnStage(true)}
        onPointerLeave={() => setOnStage(false)}
      >
        <SceneCanvas
          label="E-Call pendant reach over the care-home wing, full-wave channel"
          shadows={false}
          frameloop="demand"
          whenVisible
        >
          <DemandFrames active={onStage} selection={heightIndex} />
          <ReachCamera centre={frame.centre} span={frame.span} />
          <Scene field={field} domain={domain} heightIndex={heightIndex} onHover={setHover} />
        </SceneCanvas>
      </div>
      <Readout field={field} heightIndex={heightIndex} />
      <p className={styles.caption}>{reachCaption(field.meta, WALL_CUT_M)}</p>
    </div>
  );
}
