import { useMemo } from 'react';
import { ShapeGeometry } from 'three';
import type { Room } from '@/data/contract';
import { FLOOR_ROTATION } from '@/scene/coords';
import { polygonShape } from './shapes';
import { useFloorMaterials } from './useFloorMaterials';

function RoomFloor({ room }: { room: Room }) {
  const materials = useFloorMaterials();
  const geometry = useMemo(() => new ShapeGeometry(polygonShape(room.polygon)), [room.polygon]);
  return (
    <mesh
      geometry={geometry}
      material={materials[room.floor]}
      rotation={FLOOR_ROTATION}
      receiveShadow
    />
  );
}

/** One textured floor per room, at z = 0. */
export function Floor({ rooms }: { rooms: readonly Room[] }) {
  return (
    <group>
      {rooms.map((room) => (
        <RoomFloor key={room.id} room={room} />
      ))}
    </group>
  );
}
