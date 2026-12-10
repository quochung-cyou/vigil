import { useEffect, useMemo } from 'react';
import { AdditiveBlending, Color, MeshBasicMaterial, MeshStandardMaterial } from 'three';
import { PALETTE } from '@/scene/materials/palette';
import { radialGlowTexture } from '@/scene/materials/textures';

/**
 * Per-robot materials for the light ring and its floor pool. They animate
 * independently of every other object, so they are not shared from the library.
 */
export function useRingMaterials() {
  const materials = useMemo(
    () => ({
      ring: new MeshStandardMaterial({
        color: '#1a1410',
        emissive: new Color(PALETTE.amber),
        emissiveIntensity: 0,
        roughness: 0.4,
        toneMapped: false,
      }),
      pool: new MeshBasicMaterial({
        color: new Color(PALETTE.amber),
        map: radialGlowTexture(),
        transparent: true,
        opacity: 0,
        blending: AdditiveBlending,
        depthWrite: false,
        toneMapped: false,
      }),
    }),
    [],
  );
  useEffect(
    () => () => {
      materials.ring.dispose();
      materials.pool.dispose();
    },
    [materials],
  );
  return materials;
}
