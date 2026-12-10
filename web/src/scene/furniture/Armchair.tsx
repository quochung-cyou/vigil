import { useMaterials } from '@/scene/materials/materialsContext';
import { Post, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Upholstered high-back armchair on short oak legs (high seat for easy standing). */
export function Armchair({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const arm = Math.min(0.14, w * 0.18);
  const seatZ = 0.46;
  return (
    <group>
      <SoftBlock
        at={[0, 0.02, seatZ - 0.12]}
        size={[w - 0.02, d - 0.04, 0.16]}
        radius={0.04}
        material={m.fabricDark}
      />
      <SoftBlock
        at={[0, -0.03, seatZ - 0.02]}
        size={[w - 2 * arm, d * 0.72, 0.12]}
        radius={0.05}
        material={m.fabric}
      />
      <SoftBlock
        at={[0, d / 2 - 0.09, (seatZ + h) / 2]}
        size={[w - 2 * arm + 0.02, 0.16, h - seatZ + 0.08]}
        radius={0.06}
        material={m.fabric}
      />
      {[-1, 1].map((sx) => (
        <SoftBlock
          key={sx}
          at={[sx * (w / 2 - arm / 2), 0.01, seatZ + 0.06]}
          size={[arm, d - 0.04, 0.34]}
          radius={0.05}
          material={m.fabric}
        />
      ))}
      {[-1, 1].flatMap((sx) =>
        [-1, 1].map((sy) => (
          <Post
            key={`${sx}${sy}`}
            at={[sx * (w / 2 - 0.07), sy * (d / 2 - 0.07)]}
            z0={0}
            z1={seatZ - 0.2}
            radius={0.018}
            material={m.oak}
          />
        )),
      )}
    </group>
  );
}
