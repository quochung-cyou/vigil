/**
 * Where each night care worker actually walked over the last minute: a
 * green line through their recorded positions (the 2 Hz frames, then the
 * interpolated now). Written in place every frame into a fixed buffer
 * (DynamicFatLine): no React re-render, no allocation.
 */
import { useFrame } from '@react-three/fiber';
import { memo, useMemo, useRef } from 'react';
import { Color } from 'three';
import type { WingRecording } from '@/data/contract';
import { currentTime } from '@/data/store/playbackStore';
import { GLOW, PALETTE } from '@/scene/materials/palette';
import { DynamicFatLine, type DynamicLineHandle } from '@/scene/parts/lines';
import { writeTrail } from './wingAdapters';
import { useWingFrame } from './wingFrameContext';

/** Seconds of walking shown behind each worker. */
const WINDOW_S = 60;
const LIFT_M = 0.03;
/** Recorded frames in the window (2 Hz) plus now, with headroom. */
const CAPACITY = 160;

const COLOR = new Color(PALETTE.staff).multiplyScalar(GLOW.subtle);

function Trail({ wing, staffId }: { wing: WingRecording; staffId: string }) {
  const frame = useWingFrame();
  const line = useRef<DynamicLineHandle>(null);
  const points = useMemo(() => new Float32Array(CAPACITY * 3), []);
  useFrame(() => {
    const now = frame.current?.people.find((p) => p.id === staffId);
    const n = writeTrail(
      wing.frames,
      staffId,
      currentTime(),
      WINDOW_S,
      now ? now.position : null,
      LIFT_M,
      points,
    );
    line.current?.set(points, n);
  });
  return (
    <DynamicFatLine
      ref={line}
      capacity={CAPACITY}
      color={COLOR}
      lineWidth={2.2}
      toneMapped={false}
      transparent
      opacity={0.75}
    />
  );
}

export const StaffTrails = memo(function StaffTrails({ wing }: { wing: WingRecording }) {
  return (
    <group>
      {wing.staff.map((s) => (
        <Trail key={s.id} wing={wing} staffId={s.id} />
      ))}
    </group>
  );
});
