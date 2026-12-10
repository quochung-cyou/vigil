import type { SensorSpec } from '@/data/contract';
import { toSceneVec } from '@/scene/coords';
import { useMaterials } from '@/scene/materials/materialsContext';
import { PALETTE } from '@/scene/materials/palette';

/** The ceiling unit housing a fixed sensor: a small disc with a lens and a status dot. */
export function CeilingNode({
  sensor,
  selected = false,
}: {
  sensor: SensorSpec;
  selected?: boolean;
}) {
  const m = useMaterials();
  const [x, y, z] = toSceneVec(sensor.mount);
  return (
    <group position={[x, y + 0.03, z]}>
      <mesh material={m.robotShell} castShadow>
        <cylinderGeometry args={[0.075, 0.085, 0.035, 32]} />
      </mesh>
      <mesh position={[0, -0.02, 0]} material={m.robotFace}>
        <sphereGeometry args={[0.025, 16, 12]} />
      </mesh>
      <mesh position={[0.05, -0.016, 0]}>
        <sphereGeometry args={[0.006, 8, 6]} />
        <meshBasicMaterial color={selected ? PALETTE.amber : PALETTE.staff} toneMapped={false} />
      </mesh>
    </group>
  );
}
