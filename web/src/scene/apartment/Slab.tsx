import { useMemo } from 'react';
import { ExtrudeGeometry } from 'three';
import type { Room } from '@/data/contract';
import { offsetPolygon } from '@/lib/geometry2d';
import { FLOOR_ROTATION } from '@/scene/coords';
import { useMaterials } from '@/scene/materials/materialsContext';
import { polygonShape } from './shapes';

export const SLAB_THICKNESS_M = 0.24;
/** How far the slab runs past the room outlines (beyond the wall faces). */
const SLAB_MARGIN_M = 0.16;

/** The model's base: each room outline grown a little and extruded downward. */
export function Slab({ rooms }: { rooms: readonly Room[] }) {
  const m = useMaterials();
  const geometries = useMemo(
    () =>
      rooms.map((room) => {
        const g = new ExtrudeGeometry(polygonShape(offsetPolygon(room.polygon, SLAB_MARGIN_M)), {
          depth: SLAB_THICKNESS_M,
          bevelEnabled: true,
          bevelThickness: 0.02,
          bevelSize: 0.02,
          bevelSegments: 2,
        });
        // Extrusion runs along +z (world up after rotation); move it under the floor.
        g.translate(0, 0, -SLAB_THICKNESS_M - 0.025);
        return g;
      }),
    [rooms],
  );
  return (
    <group rotation={FLOOR_ROTATION}>
      {geometries.map((g, i) => (
        <mesh key={rooms[i]?.id ?? i} geometry={g} material={m.slab} receiveShadow />
      ))}
    </group>
  );
}
