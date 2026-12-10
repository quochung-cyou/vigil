import { FatLine } from '@/scene/parts/lines';
import { useEffect, useMemo } from 'react';
import { Shape, ShapeGeometry } from 'three';
import type { Room } from '@/data/contract';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { useMaterials } from '@/scene/materials/materialsContext';
import { PALETTE } from '@/scene/materials/palette';

/** The room the radar watches, as a dark floor with a fine outline (context, not decoration). */
export function RoomFloor({ room }: { room: Room }) {
  const m = useMaterials();
  const geometry = useMemo(() => {
    const shape = new Shape();
    room.polygon.forEach(([x, y], i) => (i === 0 ? shape.moveTo(x, y) : shape.lineTo(x, y)));
    shape.closePath();
    return new ShapeGeometry(shape);
  }, [room]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  const outline = useMemo(() => {
    const pts = room.polygon.map((p) => toScene(p, 0.004));
    const first = pts[0];
    return first ? [...pts, first] : pts;
  }, [room]);
  return (
    <group>
      <mesh geometry={geometry} rotation={FLOOR_ROTATION} material={m.slab} receiveShadow />
      <FatLine points={outline} color={PALETTE.wall} lineWidth={1} transparent opacity={0.22} />
    </group>
  );
}
