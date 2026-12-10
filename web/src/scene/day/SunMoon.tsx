/**
 * The sun and the moon travelling over the model with the day clock: the sun
 * rises in the east at 06:00, is high in the south at noon and sets in the
 * west at 18:00; the moon runs the opposite half. Presentation only.
 */
import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import { Color, type Mesh } from 'three';
import { sunAngle } from '@/data/day/daySelectors';
import { useDayStore } from '@/data/day/dayStore';
import type { Vec2 } from '@/lib/vec';
import { toScene } from '@/scene/coords';
import { GLOW, PALETTE } from '@/scene/materials/palette';

function arcPosition(
  center: Vec2,
  radius: number,
  height: number,
  a: number,
): [number, number, number] {
  const x = center[0] + Math.cos(a) * radius;
  const y = center[1] - Math.sin(a) * radius * 0.55;
  return toScene([x, y], Math.sin(a) * height + 0.4);
}

export function SunMoon({
  center,
  radius,
  height,
}: {
  center: Vec2;
  radius: number;
  height: number;
}) {
  const sun = useRef<Mesh>(null);
  const moon = useRef<Mesh>(null);
  const sunColor = useMemo(() => new Color('#ffd28a').multiplyScalar(GLOW.strong * 1.5), []);
  const moonColor = useMemo(() => new Color(PALETTE.moonlight).multiplyScalar(GLOW.medium), []);

  useFrame(() => {
    const a = sunAngle(useDayStore.getState().clockS);
    if (sun.current) {
      sun.current.position.set(...arcPosition(center, radius, height, a));
      sun.current.visible = Math.sin(a) > -0.05;
    }
    if (moon.current) {
      moon.current.position.set(...arcPosition(center, radius, height, a + Math.PI));
      moon.current.visible = Math.sin(a + Math.PI) > -0.05;
    }
  });

  return (
    <group>
      <mesh ref={sun}>
        <sphereGeometry args={[0.32, 32, 20]} />
        <meshBasicMaterial color={sunColor} toneMapped={false} />
      </mesh>
      <mesh ref={moon}>
        <sphereGeometry args={[0.22, 32, 20]} />
        <meshBasicMaterial color={moonColor} toneMapped={false} />
      </mesh>
    </group>
  );
}
