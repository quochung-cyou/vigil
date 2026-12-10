import { useMaterials } from '@/scene/materials/materialsContext';
import { Post, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Oak dining table: 40 mm top on four slim legs. */
export function Table({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const inset = 0.07;
  return (
    <group>
      <SoftBlock at={[0, 0, h - 0.02]} size={[w, d, 0.04]} radius={0.012} material={m.oak} />
      {[-1, 1].flatMap((sx) =>
        [-1, 1].map((sy) => (
          <Post
            key={`${sx}${sy}`}
            at={[sx * (w / 2 - inset), sy * (d / 2 - inset)]}
            z0={0}
            z1={h - 0.04}
            radius={0.022}
            material={m.oak}
          />
        )),
      )}
    </group>
  );
}
