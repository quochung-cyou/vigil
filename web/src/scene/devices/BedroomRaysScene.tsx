/**
 * The bedroom's two audio paths as rays: the direct sound and the six first-order
 * reflections (image-source method) from bedroom_acoustics.json. Line opacity follows the
 * reflection's level relative to the direct sound at 1 kHz; the room is its outline.
 * Every line stays mounted; the selected path only changes opacities.
 */
import { seriesColor, type SeriesSlot } from '@/charts/series';
import type { BedroomAcoustics } from '@/data/devices/devicesEvidence';
import type { Vec3 } from '@/lib/vec';
import { toSceneVec, type SceneVec3 } from '@/scene/coords';
import { FatLine } from '@/scene/parts/lines';
import { rayOpacity, resolveCssColor } from './rays';

const OUTLINE = '#6b6a65';

function outline(size: Vec3): SceneVec3[][] {
  const [x, y, z] = size;
  const corners: Vec3[] = [
    [0, 0, 0],
    [x, 0, 0],
    [x, y, 0],
    [0, y, 0],
  ];
  const loop: Vec3[] = [...corners, [0, 0, 0]];
  const at = (h: number) => loop.map((c) => toSceneVec([c[0], c[1], h]));
  return [at(0), at(z), ...corners.map((c) => [toSceneVec(c), toSceneVec([c[0], c[1], z])])];
}

export interface BedroomRaysSceneProps {
  acoustics: BedroomAcoustics;
  selected: number;
}

export function BedroomRaysScene({ acoustics, selected }: BedroomRaysSceneProps) {
  const lines = outline(acoustics.sizeM);
  return (
    <group position={[-acoustics.sizeM[0] / 2, 0, acoustics.sizeM[1] / 2]}>
      <hemisphereLight args={['#ffffff', '#202020', 1.0]} />
      {lines.map((pts, i) => (
        <FatLine key={`o${i}`} points={pts} color={OUTLINE} lineWidth={1} />
      ))}
      {acoustics.paths.map((p, k) => {
        const color = resolveCssColor(seriesColor(((k % 3) + 1) as SeriesSlot));
        const on = k === selected;
        const s = toSceneVec(p.source);
        const r = toSceneVec(p.receiver);
        return (
          <group key={p.path}>
            <FatLine
              points={[s, r]}
              color={color}
              lineWidth={3}
              transparent
              opacity={on ? 1 : 0.12}
            />
            {p.firstOrder.map((f) => (
              <FatLine
                key={f.surface}
                points={[s, toSceneVec(f.point), r]}
                color={color}
                lineWidth={1.5}
                transparent
                opacity={on ? rayOpacity(f.levelDb) : 0.05}
              />
            ))}
            <mesh position={s}>
              <sphereGeometry args={[0.07, 16, 12]} />
              <meshBasicMaterial color={color} transparent opacity={on ? 1 : 0.25} />
            </mesh>
            <mesh position={r}>
              <torusGeometry args={[0.09, 0.025, 8, 24]} />
              <meshBasicMaterial color={color} transparent opacity={on ? 1 : 0.25} />
            </mesh>
          </group>
        );
      })}
    </group>
  );
}
