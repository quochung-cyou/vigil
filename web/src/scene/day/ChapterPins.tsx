/**
 * Chapter markers standing on the day ring: staff visits (green), the
 * robot's help (amber), raised alerts and alarms (status colours), and the
 * detailed episodes as amber pins with a "Watch" chip that opens the 10 Hz
 * twin.
 */
import { Html } from '@react-three/drei';
import { useMemo } from 'react';
import { Color } from 'three';
import { isRobotHelp, type Chapter } from '@/data/day/chapters';
import { formatClock } from '@/lib/format';
import type { Vec2 } from '@/lib/vec';
import { toScene } from '@/scene/coords';
import { GLOW, PALETTE } from '@/scene/materials/palette';
import { clockAngle } from './ringModel';
import styles from './day.module.css';

const HEIGHT: Record<Chapter['kind'], number> = {
  episode: 0.9,
  alarm: 0.5,
  visit: 0.28,
  robot: 0.2,
};

function pinColor(c: Chapter): string {
  if (c.kind === 'episode' || c.kind === 'robot') return PALETTE.amber;
  if (c.kind === 'alarm')
    return c.severity === 'Alarm' ? PALETTE.alarm.critical : PALETTE.alarm.warning;
  return PALETTE.staff;
}

export function ChapterPins({
  chapters,
  center,
  radius,
  midnight,
  onPick,
}: {
  chapters: readonly Chapter[];
  center: Vec2;
  radius: number;
  midnight: number;
  /** Go to a chapter: the view's playback seeks to its day-clock time (one clock, one recording). */
  onPick: (clockS: number) => void;
}) {
  const pins = useMemo(
    () =>
      chapters
        // Staff visits and the robot's help are pins on the ring (visual audit, Day);
        // the robot's other movements are not.
        .filter((c) => c.kind !== 'robot' || isRobotHelp(c))
        .map((c) => {
          const a = clockAngle(c.startS, midnight);
          const r = radius + (c.kind === 'visit' ? 0 : 0.05);
          return {
            c,
            at: [center[0] + Math.cos(a) * r, center[1] + Math.sin(a) * r] as Vec2,
            color: new Color(pinColor(c)).multiplyScalar(GLOW.medium),
          };
        }),
    [chapters, center, radius, midnight],
  );
  return (
    <group>
      {pins.map(({ c, at, color }) => (
        <group key={c.id} position={toScene(at, -0.12)}>
          <mesh position={[0, HEIGHT[c.kind] / 2, 0]}>
            <cylinderGeometry args={[0.012, 0.012, HEIGHT[c.kind], 8]} />
            <meshBasicMaterial color={color} toneMapped={false} />
          </mesh>
          <mesh position={[0, HEIGHT[c.kind], 0]}>
            <sphereGeometry args={[c.kind === 'episode' ? 0.07 : 0.04, 14, 10]} />
            <meshBasicMaterial color={color} toneMapped={false} />
          </mesh>
          {c.kind === 'episode' ? (
            <Html position={[0, HEIGHT.episode + 0.25, 0]} center zIndexRange={[18, 0]}>
              <button
                type="button"
                className={styles.watch}
                onClick={() => onPick(c.startS)}
                title={c.label}
              >
                ▶ Watch {formatClock(c.startS, false)}
              </button>
            </Html>
          ) : null}
        </group>
      ))}
    </group>
  );
}
