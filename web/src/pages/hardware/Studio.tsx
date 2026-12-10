/**
 * The robot's studio set: the stage kit's lights aimed at the subject, a
 * pedestal with an amber rim, and a soft contact shadow.
 */
import { useEffect, useMemo } from 'react';
import { MeshBasicMaterial } from 'three';
import type { Vec3 } from '@/lib/vec';
import { StageLights } from '@/scene/env/StageLights';
import { PALETTE } from '@/scene/materials/palette';
import { useMaterials } from '@/scene/materials/materialsContext';
import { radialGlowTexture } from '@/scene/materials/textures';

const PEDESTAL_H = 0.09;

export function Studio({
  radius,
  target,
  subjectRadius,
}: {
  /** Pedestal radius (m). */
  radius: number;
  /** World centre of the subject the lights aim at. */
  target: Vec3;
  /** Subject radius (m): light distances and the shadow frustum. */
  subjectRadius: number;
}) {
  const m = useMaterials();
  const contact = useMemo(
    () =>
      new MeshBasicMaterial({
        color: '#000000',
        map: radialGlowTexture(),
        transparent: true,
        opacity: 0.75,
        depthWrite: false,
      }),
    [],
  );
  useEffect(() => () => contact.dispose(), [contact]);
  return (
    <>
      <StageLights target={target} radius={subjectRadius} mode="night" />
      <mesh position={[0, -PEDESTAL_H / 2, 0]} material={m.pedestal} receiveShadow>
        <cylinderGeometry args={[radius, radius * 1.03, PEDESTAL_H, 128]} />
      </mesh>
      <mesh position={[0, 0.0015, 0]} rotation={[-Math.PI / 2, 0, 0]}>
        <ringGeometry args={[radius - 0.014, radius - 0.004, 160]} />
        <meshBasicMaterial color={PALETTE.amber} toneMapped={false} transparent opacity={0.55} />
      </mesh>
      <mesh
        position={[0, 0.002, 0]}
        rotation={[-Math.PI / 2, 0, 0]}
        material={contact}
        renderOrder={1}
      >
        <planeGeometry args={[0.95, 0.95]} />
      </mesh>
    </>
  );
}
