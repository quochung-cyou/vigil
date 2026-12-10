import { useMaterials } from '@/scene/materials/materialsContext';
import { Bar, Block, Post, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Wall-hung basin with an open knee space (wheelchair access), mixer tap and mirror. */
export function Sink({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const back = d / 2;
  return (
    <group>
      <SoftBlock at={[0, 0, h - 0.07]} size={[w, d, 0.14]} radius={0.03} material={m.ceramic} />
      <SoftBlock
        at={[0, -0.03, h - 0.035]}
        size={[w * 0.74, d * 0.56, 0.05]}
        radius={0.02}
        material={m.offWhite}
      />
      <Post at={[0, back - 0.06]} z0={h} z1={h + 0.13} radius={0.012} material={m.chrome} />
      <Bar
        from={[0, back - 0.06, h + 0.13]}
        to={[0, back - 0.17, h + 0.12]}
        radius={0.01}
        material={m.chrome}
      />
      <Bar
        from={[0.04, back - 0.06, h + 0.09]}
        to={[0.04, back - 0.12, h + 0.11]}
        radius={0.006}
        material={m.chrome}
      />
      <Block at={[0, back - 0.008, h + 0.5]} size={[w * 0.82, 0.012, 0.62]} material={m.mirror} />
      <Bar
        from={[0, back - 0.04, h - 0.14]}
        to={[0, back - 0.04, h - 0.42]}
        radius={0.02}
        material={m.chrome}
      />
    </group>
  );
}
