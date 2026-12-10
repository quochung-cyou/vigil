/**
 * The amber light ring at the seam between body and dome, the light pool it
 * throws on the floor, and a small point light that warms nearby surfaces.
 */
import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import type { Group, Mesh, PointLight } from 'three';
import { GLOW, PALETTE } from '@/scene/materials/palette';
import { approachLevels, ringLevels, type RingLevels } from './lightRingMath';
import { PartLabel } from './PartLabel';
import type { RobotPartProps } from './robotFrame';
import { useRingMaterials } from './useRingMaterials';

/** Floor pool diameter in base diameters. */
const POOL_SPAN = 3.6;
/** Peak point-light intensity (candela at full level). */
const POINT_INTENSITY = 1.6;

export function LightRing({ dims, frame, labels }: RobotPartProps) {
  const materials = useRingMaterials();
  const ring = useRef<Group>(null);
  const pool = useRef<Mesh>(null);
  const light = useRef<PointLight>(null);
  const levels = useRef<RingLevels>({ ring: 0, pool: 0, point: 0 });

  useFrame((_, dt) => {
    const { pose, offsets, elapsed } = frame.current;
    const target = ringLevels(pose?.light ?? 'Off', elapsed);
    levels.current = approachLevels(levels.current, target, Math.min(dt, 0.1));
    const l = levels.current;
    materials.ring.emissiveIntensity = GLOW.strong * l.ring;
    materials.pool.opacity = 0.38 * l.pool;
    if (pool.current) pool.current.visible = l.pool > 0.01;
    // Intensity only, never `visible`: three.js builds every shader for the number of
    // visible lights, so hiding a light recompiles every material in the scene.
    if (light.current) light.current.intensity = POINT_INTENSITY * l.point;
    if (ring.current) ring.current.position.y = offsets.ring;
  });

  const span = dims.baseRadius * 2 * POOL_SPAN;
  return (
    <group>
      <group ref={ring}>
        <mesh
          position={[0, dims.ring.z, 0]}
          rotation={[Math.PI / 2, 0, 0]}
          material={materials.ring}
        >
          <torusGeometry args={[dims.ring.radius, dims.ring.tube, 10, 96]} />
        </mesh>
        <PartLabel
          at={[-dims.ring.radius, dims.ring.z, 0]}
          title="Light ring"
          detail="amber ≥ 590 nm"
          visible={labels}
        />
      </group>
      <mesh
        ref={pool}
        position={[0, 0.004, 0]}
        rotation={[-Math.PI / 2, 0, 0]}
        material={materials.pool}
        renderOrder={2}
      >
        <planeGeometry args={[span, span]} />
      </mesh>
      <pointLight
        ref={light}
        position={[0, dims.ring.z * 0.5, 0]}
        color={PALETTE.amber}
        distance={span * 1.6}
        decay={2}
        intensity={0}
      />
    </group>
  );
}
