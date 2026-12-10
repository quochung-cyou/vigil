import { useMaterials } from '@/scene/materials/materialsContext';
import { Post, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Low two- or three-seat sofa with loose seat and back cushions. */
export function Sofa({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const arm = 0.16;
  const seats = w > 1.7 ? 3 : 2;
  const inner = w - 2 * arm;
  const cw = inner / seats;
  return (
    <group>
      <SoftBlock
        at={[0, 0.02, 0.24]}
        size={[w, d - 0.04, 0.26]}
        radius={0.05}
        material={m.fabricDark}
      />
      {Array.from({ length: seats }, (_, i) => {
        const x = -inner / 2 + cw * (i + 0.5);
        return (
          <group key={i}>
            <SoftBlock
              at={[x, -0.06, 0.42]}
              size={[cw - 0.015, d * 0.64, 0.13]}
              radius={0.05}
              material={m.fabric}
            />
            <SoftBlock
              at={[x, d / 2 - 0.13, 0.6]}
              size={[cw - 0.02, 0.2, h - 0.3]}
              radius={0.07}
              material={m.fabric}
            />
          </group>
        );
      })}
      {[-1, 1].map((sx) => (
        <SoftBlock
          key={sx}
          at={[sx * (w / 2 - arm / 2), 0.01, 0.36]}
          size={[arm, d - 0.02, 0.52]}
          radius={0.06}
          material={m.fabric}
        />
      ))}
      {[-1, 1].flatMap((sx) =>
        [-1, 1].map((sy) => (
          <Post
            key={`${sx}${sy}`}
            at={[sx * (w / 2 - 0.08), sy * (d / 2 - 0.08)]}
            z0={0}
            z1={0.11}
            radius={0.02}
            material={m.oakDark}
          />
        )),
      )}
    </group>
  );
}
