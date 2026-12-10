import { useEffect, useMemo } from 'react';
import { MeshStandardMaterial } from 'three';
import type { FloorMaterial } from '@/data/contract';
import { PALETTE } from '@/scene/materials/palette';
import { oakTexture, tileTexture } from '@/scene/materials/textures';

/** Floor finishes with procedural textures; 1 texture unit = 1 m (UVs are metres). */
export function useFloorMaterials(): Record<FloorMaterial, MeshStandardMaterial> {
  const materials = useMemo(
    () => ({
      Oak: new MeshStandardMaterial({ map: oakTexture(), roughness: 0.55, color: '#ffffff' }),
      Tile: new MeshStandardMaterial({ map: tileTexture(), roughness: 0.3, color: '#ffffff' }),
      Vinyl: new MeshStandardMaterial({ color: PALETTE.floor.vinyl, roughness: 0.7 }),
    }),
    [],
  );
  useEffect(
    () => () => {
      for (const m of Object.values(materials)) m.dispose();
    },
    [materials],
  );
  return materials;
}
