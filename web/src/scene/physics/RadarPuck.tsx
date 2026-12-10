import { useMemo } from 'react';
import { Color } from 'three';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec } from '@/scene/coords';
import { UNIT_CYLINDER } from '@/scene/materials/geometries';
import { useMaterials } from '@/scene/materials/materialsContext';
import { GLOW, PALETTE } from '@/scene/materials/palette';

/** The radar module on the ceiling: a small dark disc with a glowing aperture. */
export function RadarPuck({ mount }: { mount: Vec3 }) {
  const m = useMaterials();
  const glow = useMemo(() => new Color(PALETTE.radar).multiplyScalar(GLOW.medium), []);
  return (
    <group position={toSceneVec(mount)}>
      <mesh
        geometry={UNIT_CYLINDER}
        material={m.darkMetal}
        scale={[0.07, 0.03, 0.07]}
        position={[0, 0.012, 0]}
      />
      <mesh geometry={UNIT_CYLINDER} scale={[0.034, 0.004, 0.034]} position={[0, -0.005, 0]}>
        <meshBasicMaterial color={glow} toneMapped={false} />
      </mesh>
      <pointLight color={PALETTE.radar} intensity={0.6} distance={1.2} decay={2} />
    </group>
  );
}
