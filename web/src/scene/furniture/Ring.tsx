import type { Material } from 'three';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec } from '@/scene/coords';

/** A torus (wheel rim, tyre, seat ring) whose axle lies along local x or y, or is vertical (z). */
export function Ring({
  at,
  radius,
  tube,
  axis,
  material,
}: {
  at: Vec3;
  radius: number;
  tube: number;
  axis: 'x' | 'y' | 'z';
  material: Material;
}) {
  // A torus lies in its local XY plane (axle along scene z = world −y).
  const rotation: [number, number, number] =
    axis === 'x' ? [0, Math.PI / 2, 0] : axis === 'y' ? [0, 0, 0] : [Math.PI / 2, 0, 0];
  return (
    <mesh position={toSceneVec(at)} rotation={rotation} material={material} castShadow>
      <torusGeometry args={[radius, tube, 10, 40]} />
    </mesh>
  );
}
