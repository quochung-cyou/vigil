/**
 * "The AI sees this object": a glowing violet outline box with a faint
 * fill, slightly larger than the footprint. Drawn in canonical space.
 */
import { Edges } from '@react-three/drei';
import { useMemo } from 'react';
import { AdditiveBlending, Color } from 'three';
import { toScene } from '@/scene/coords';
import { GLOW, PALETTE } from '@/scene/materials/palette';

const PAD = 0.05;

export function DetectionCuboid({ w, d, h }: { w: number; d: number; h: number }) {
  const color = useMemo(() => new Color(PALETTE.detection).multiplyScalar(GLOW.subtle), []);
  const size: [number, number, number] = [w + PAD, h + PAD / 2, d + PAD];
  return (
    <mesh position={toScene([0, 0], size[1] / 2)} renderOrder={2}>
      <boxGeometry args={size} />
      <meshBasicMaterial
        color={PALETTE.detection}
        transparent
        opacity={0.035}
        depthWrite={false}
        blending={AdditiveBlending}
        toneMapped={false}
      />
      <Edges lineWidth={1.4} color={color} toneMapped={false} transparent opacity={0.9} />
    </mesh>
  );
}
