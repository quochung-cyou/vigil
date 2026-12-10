import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import { CylinderGeometry, DoubleSide, type PointLight } from 'three';
import { toScene } from '@/scene/coords';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { useMaterials } from '@/scene/materials/materialsContext';
import { PALETTE } from '@/scene/materials/palette';
import { Post } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Night-time glow of the lamp when the room lights are off (a dim warm night light). */
const NIGHT_GLOW = 0.18;
/** Top radius of the shade as a fraction of the bottom radius. */
const SHADE_TAPER = 0.78;
/**
 * The shade as a unit open cone (bottom radius 1, height 1), scaled per lamp.
 * Scaling x/z by the radius and y by the height gives exactly the tapered
 * shade, and no geometry depends on the lamp's height: drawing the lamp cut
 * (FurnitureItem) re-scales it instead of building a new cylinder.
 */
const UNIT_SHADE = new CylinderGeometry(SHADE_TAPER, 1, 1, 32, 1, true);

/** Floor lamp with a fabric shade; brightens with the room light level. */
export function FloorLamp({ w, h }: ModelProps) {
  const m = useMaterials();
  const frame = useSceneFrame();
  const light = useRef<PointLight>(null);
  const shadeH = Math.min(0.3, h * 0.2);
  const shadeR = w * 0.48;

  useFrame(() => {
    const level = Math.max(NIGHT_GLOW, frame.current?.roomLight ?? 0);
    if (light.current) light.current.intensity = level * 2.2;
    m.lampShade.emissiveIntensity = 0.35 + level * 1.6;
  });

  return (
    <group>
      <Post at={[0, 0]} z0={0} z1={0.02} radius={w * 0.42} material={m.darkMetal} />
      <Post at={[0, 0]} z0={0.02} z1={h - shadeH * 0.6} radius={0.011} material={m.darkMetal} />
      <mesh
        geometry={UNIT_SHADE}
        position={toScene([0, 0], h - shadeH / 2)}
        scale={[shadeR, shadeH, shadeR]}
        material={m.lampShade}
        castShadow
      />
      <mesh position={toScene([0, 0], h - shadeH * 0.55)}>
        <sphereGeometry args={[0.03, 12, 8]} />
        <meshBasicMaterial color={PALETTE.lampGlow} toneMapped={false} side={DoubleSide} />
      </mesh>
      <pointLight
        ref={light}
        position={toScene([0, 0], h - shadeH * 0.6)}
        color={PALETTE.lampGlow}
        intensity={0.4}
        distance={3.2}
        decay={2}
      />
    </group>
  );
}
