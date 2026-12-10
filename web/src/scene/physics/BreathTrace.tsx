import { useFrame } from '@react-three/fiber';
import { useMemo, useRef, useState } from 'react';
import type { RadarTrace } from '@/data/contract';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackStore } from '@/data/store/playbackStore';
import type { Vec2, Vec3 } from '@/lib/vec';
import { toSceneVec } from '@/scene/coords';
import { PALETTE } from '@/scene/materials/palette';
import { StageLabel } from '@/scene/labels/LabelLayer';
import { DynamicFatLine, FatLine, type DynamicLineHandle } from '@/scene/parts/lines';
import { TRACE_GAIN, TRACE_WINDOW_S } from './physicsConstants';
import { fillTraceBuffer, radarActiveAt, traceFromFrames, traceFromRadar } from './traceSamples';

const SAMPLES = 240;

export interface BreathTraceProps {
  residentId: string;
  /** Start of the trace (oldest sample), world floor point. */
  from: Vec2;
  /** End of the trace ("now"), world floor point. */
  to: Vec2;
  heightM: number;
  /** The radar's own displacement; without it the simulator's chest excursion is drawn. */
  radarTrace?: RadarTrace;
}

/** A glowing oscilloscope line in the room: the last 20 s of chest motion. */
export function BreathTrace({ residentId, from, to, heightM, radarTrace }: BreathTraceProps) {
  const line = useRef<DynamicLineHandle>(null);
  const [active, setActive] = useState(true);
  const buffer = useMemo(() => new Float32Array(SAMPLES * 3), []);
  const place = useMemo(() => {
    return (u: number, d: number): [number, number, number] =>
      toSceneVec([
        from[0] + (to[0] - from[0]) * u,
        from[1] + (to[1] - from[1]) * u,
        heightM + d * TRACE_GAIN,
      ]);
  }, [from, to, heightM]);
  const baseline = useMemo(() => [place(0, 0), place(1, 0)], [place]);

  useFrame(() => {
    const feed = useFeedStore.getState().feed;
    const t = usePlaybackStore.getState().t;
    if (!feed || !line.current) return;
    const points = radarTrace
      ? traceFromRadar(radarTrace, t, TRACE_WINDOW_S)
      : traceFromFrames(feed.frames, residentId, t, TRACE_WINDOW_S);
    fillTraceBuffer(points, buffer, place);
    line.current.set(buffer, SAMPLES);
    const nowActive = radarTrace ? radarActiveAt(radarTrace, t) : true;
    if (nowActive !== active) setActive(nowActive);
  });

  const mid = useMemo<Vec3>(
    () => [(from[0] + to[0]) / 2, (from[1] + to[1]) / 2, heightM],
    [from, to, heightM],
  );
  const source = radarTrace ? 'Radar · band-passed chest motion' : 'Chest motion (simulator)';
  return (
    <group>
      <FatLine
        points={baseline}
        color={PALETTE.resident}
        lineWidth={1}
        transparent
        opacity={0.25}
      />
      <DynamicFatLine
        ref={line}
        capacity={SAMPLES}
        color={PALETTE.radar}
        lineWidth={2.5}
        toneMapped={false}
        transparent
        opacity={active ? 0.95 : 0.35}
      />
      <StageLabel
        position={mid}
        title={active ? source : 'Radar paused'}
        caption={`Last ${TRACE_WINDOW_S} s, motion ×${TRACE_GAIN}`}
        tone={active ? 'default' : 'muted'}
      />
    </group>
  );
}
