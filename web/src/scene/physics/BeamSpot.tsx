import { useMemo } from 'react';
import { AdditiveBlending, Color } from 'three';
import type { Vec3 } from '@/lib/vec';
import { FLOOR_ROTATION, toSceneVec } from '@/scene/coords';
import { GLOW } from '@/scene/materials/palette';
import { radialGlowTexture } from '@/scene/materials/textures';

/** The beam's footprint where it meets the chest: a soft glowing disc of the beam's radius. */
export function BeamSpot({ at, radius, color }: { at: Vec3; radius: number; color: string }) {
  const texture = useMemo(() => radialGlowTexture(), []);
  const tint = useMemo(() => new Color(color).multiplyScalar(GLOW.subtle), [color]);
  return (
    <mesh position={toSceneVec(at)} rotation={FLOOR_ROTATION} renderOrder={4}>
      <planeGeometry args={[radius * 2.6, radius * 2.6]} />
      <meshBasicMaterial
        map={texture}
        color={tint}
        transparent
        opacity={0.75}
        depthWrite={false}
        blending={AdditiveBlending}
        toneMapped={false}
      />
    </mesh>
  );
}
