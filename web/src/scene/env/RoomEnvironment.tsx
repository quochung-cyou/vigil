/**
 * A procedural environment map (rendered once from light panels, no image
 * files) so chrome, ceramic and clear-coated surfaces have something soft to
 * reflect. Kept dim at night.
 */
import { Environment, Lightformer } from '@react-three/drei';
import { PALETTE } from '@/scene/materials/palette';

export function RoomEnvironment({ intensity = 0.3 }: { intensity?: number }) {
  return (
    <Environment resolution={128} frames={1} environmentIntensity={intensity}>
      <color attach="background" args={['#0c0a09']} />
      <Lightformer
        form="rect"
        intensity={2.4}
        color={PALETTE.keyLight}
        position={[0, 6, 0]}
        rotation-x={Math.PI / 2}
        scale={[10, 6, 1]}
      />
      <Lightformer
        form="rect"
        intensity={1.6}
        color={PALETTE.moonlight}
        position={[0, 2.5, 9]}
        scale={[9, 2.5, 1]}
      />
      <Lightformer
        form="rect"
        intensity={0.8}
        color="#ffffff"
        position={[-9, 2, 0]}
        rotation-y={Math.PI / 2}
        scale={[8, 2, 1]}
      />
    </Environment>
  );
}
