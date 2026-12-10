import { useMaterials } from '@/scene/materials/materialsContext';
import { Ball, Block, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Oak bedside table with one drawer line and a small knob. */
export function Nightstand({ w, d, h }: ModelProps) {
  const m = useMaterials();
  return (
    <group>
      <Block
        at={[0, 0, (h - 0.03) / 2 + 0.03]}
        size={[w - 0.02, d - 0.02, h - 0.06]}
        material={m.oak}
      />
      <SoftBlock at={[0, 0, h - 0.015]} size={[w, d, 0.03]} radius={0.008} material={m.offWhite} />
      <Block at={[0, 0, 0.015]} size={[w - 0.06, d - 0.06, 0.03]} material={m.oakDark} />
      <Block
        at={[0, -d / 2 + 0.008, h * 0.64]}
        size={[w * 0.86, 0.004, 0.006]}
        material={m.oakDark}
        cast={false}
      />
      <Ball at={[0, -d / 2 + 0.002, h * 0.76]} radius={0.014} material={m.chrome} />
    </group>
  );
}
