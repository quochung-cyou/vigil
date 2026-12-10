import { useMemo } from 'react';
import { AdditiveBlending, Color } from 'three';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { GLOW, PALETTE } from '@/scene/materials/palette';

/** A green ring on the floor under a staff member (identity by colour and shape). */
export function StaffMarker() {
  const color = useMemo(() => new Color(PALETTE.staff).multiplyScalar(GLOW.subtle), []);
  return (
    <mesh position={toScene([0, 0], 0.012)} rotation={FLOOR_ROTATION} renderOrder={2}>
      <ringGeometry args={[0.32, 0.36, 48]} />
      <meshBasicMaterial
        color={color}
        transparent
        opacity={0.85}
        toneMapped={false}
        depthWrite={false}
        blending={AdditiveBlending}
      />
    </mesh>
  );
}
