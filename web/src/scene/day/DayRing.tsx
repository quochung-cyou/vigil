/**
 * A glowing 24-hour ring around the apartment model: the resident's day as
 * coloured arcs, hour ticks, and a bright cursor at the day clock. Click the
 * ring to jump to that time.
 */
import { Html } from '@react-three/drei';
import { useFrame, type ThreeEvent } from '@react-three/fiber';
import { useMemo, useRef, useState } from 'react';
import { AdditiveBlending, Color, type Group } from 'three';
import type { StateSpan } from '@/data/contract';
import { DAY_S } from '@/data/day/daySelectors';
import { useDayStore } from '@/data/day/dayStore';
import { formatClock } from '@/lib/format';
import type { Vec2 } from '@/lib/vec';
import { FLOOR_ROTATION, fromScene, toScene, yawToScene } from '@/scene/coords';
import { GLOW } from '@/scene/materials/palette';
import { ACTIVITY_COLOR } from './dayPalette';
import {
  ACTIVITY_LABEL,
  MIN_PROTECTED_DRAW_S,
  angleClock,
  arcAt,
  clockAngle,
  dayArcs,
  drawnInterval,
  isProtected,
  type Arc,
} from './ringModel';
import styles from './day.module.css';

export interface DayRingProps {
  center: Vec2;
  radius: number;
  timeline: readonly StateSpan[];
  /** World direction of 00:00 on the dial. */
  midnight: number;
  /** Height of the ring plane (below the slab top). */
  z?: number;
  /** A click on the ring at day clock `clockS` (the resident view seeks its playback there). */
  onPick: (clockS: number) => void;
}

const WIDTH = 0.28;

/**
 * The ring's transparent pick surface: click to jump to a time; hover to read
 * the activity and its times at the pointer (visual audit, Day: labels on
 * the ring instead of a legend card). Owns the hover state, so moving the
 * pointer re-renders only the label, never the arcs.
 */
function RingPicker({
  arcs,
  center,
  radius,
  midnight,
  onPick,
}: {
  arcs: readonly Arc[];
  center: Vec2;
  radius: number;
  midnight: number;
  onPick: (clockS: number) => void;
}) {
  const [hover, setHover] = useState<{ at: Vec2; arc: Arc } | null>(null);
  const clockOf = (e: ThreeEvent<PointerEvent | MouseEvent>) => {
    const [x, y] = fromScene(e.point);
    return {
      clock: angleClock(Math.atan2(y - center[1], x - center[0]), midnight),
      at: [x - center[0], y - center[1]] as Vec2,
    };
  };
  return (
    <>
      <mesh
        rotation={FLOOR_ROTATION}
        onClick={(e) => {
          e.stopPropagation();
          onPick(clockOf(e).clock);
        }}
        onPointerMove={(e) => {
          const { clock, at } = clockOf(e);
          const arc = arcAt(arcs, clock);
          setHover((h) =>
            arc
              ? h?.arc === arc && Math.hypot(h.at[0] - at[0], h.at[1] - at[1]) < 0.15
                ? h
                : { at, arc }
              : null,
          );
        }}
        onPointerOut={() => setHover(null)}
      >
        <ringGeometry args={[radius - WIDTH, radius + WIDTH * 1.4, 160]} />
        <meshBasicMaterial color="#ffffff" transparent opacity={0.025} depthWrite={false} />
      </mesh>
      {hover ? (
        <Html
          position={toScene(hover.at, 0.15)}
          center
          className={styles.ringLabel}
          pointerEvents="none"
        >
          <strong>{ACTIVITY_LABEL[hover.arc.activity]}</strong>
          <span>
            {formatClock(hover.arc.startS, false)}–{formatClock(hover.arc.endS, false)}
          </span>
        </Html>
      ) : null}
    </>
  );
}

export function DayRing({ center, radius, timeline, midnight, z = -0.12, onPick }: DayRingProps) {
  const arcs = useMemo(() => dayArcs(timeline), [timeline]);
  const cursor = useRef<Group>(null);
  const colors = useMemo(
    () =>
      new Map(
        arcs.map((a) => [a, new Color(ACTIVITY_COLOR[a.activity]).multiplyScalar(GLOW.subtle)]),
      ),
    [arcs],
  );

  useFrame(() => {
    if (!cursor.current) return;
    // The clock hand only within the day: the evening before (and anything
    // after midnight) is not on this ring.
    const clockS = useDayStore.getState().clockS;
    cursor.current.visible = clockS >= 0 && clockS < DAY_S;
    cursor.current.rotation.y = yawToScene(clockAngle(clockS, midnight));
  });

  return (
    <group position={toScene(center, z)}>
      <RingPicker
        arcs={arcs}
        center={center}
        radius={radius}
        midnight={midnight}
        onPick={onPick}
      />

      {arcs.map((arc) => {
        // Protected arcs (floor, bathroom, away) are widened to stay visible
        // and drawn on top, a little wider than the rest.
        const shown = drawnInterval(arc, MIN_PROTECTED_DRAW_S);
        const raised = isProtected(arc.activity);
        const start = clockAngle(shown.endS, midnight);
        const length = ((shown.endS - shown.startS) / DAY_S) * Math.PI * 2;
        const half = raised ? WIDTH * 0.65 : WIDTH / 2;
        return (
          <mesh
            key={arc.startS}
            rotation={FLOOR_ROTATION}
            position={[0, raised ? 0.004 : 0.002, 0]}
            renderOrder={raised ? 3 : 2}
          >
            <ringGeometry
              args={[
                radius - half,
                radius + half,
                Math.max(2, Math.ceil(length * 40)),
                1,
                start + 0.004,
                Math.max(0.002, length - 0.008),
              ]}
            />
            <meshBasicMaterial
              color={colors.get(arc)}
              transparent
              opacity={0.9}
              toneMapped={false}
              depthWrite={false}
              blending={AdditiveBlending}
            />
          </mesh>
        );
      })}
      {Array.from({ length: 24 }, (_, h) => {
        const a = clockAngle(h * 3600, midnight);
        const major = h % 6 === 0;
        const r0 = radius + WIDTH * 0.9;
        const r1 = r0 + (major ? 0.32 : 0.14);
        return (
          <group key={h}>
            <mesh
              position={toScene([Math.cos(a) * ((r0 + r1) / 2), Math.sin(a) * ((r0 + r1) / 2)], 0)}
              rotation={[0, yawToScene(a), 0]}
            >
              <boxGeometry args={[r1 - r0, 0.01, major ? 0.03 : 0.015]} />
              <meshBasicMaterial color="#c3c2b7" transparent opacity={major ? 0.7 : 0.35} />
            </mesh>
            {major ? (
              <Html
                position={toScene([Math.cos(a) * (r1 + 0.32), Math.sin(a) * (r1 + 0.32)], 0)}
                center
                className={styles.hour}
                pointerEvents="none"
              >
                {String(h).padStart(2, '0')}:00
              </Html>
            ) : null}
          </group>
        );
      })}
      <group ref={cursor}>
        <mesh position={[radius, 0.05, 0]}>
          <sphereGeometry args={[0.11, 20, 14]} />
          <meshBasicMaterial
            color={new Color('#ffffff').multiplyScalar(GLOW.strong)}
            toneMapped={false}
          />
        </mesh>
        <mesh position={[radius / 2 + 0.3, 0.01, 0]}>
          <boxGeometry args={[radius - 0.6, 0.006, 0.02]} />
          <meshBasicMaterial color="#ffffff" transparent opacity={0.25} toneMapped={false} />
        </mesh>
      </group>
    </group>
  );
}
