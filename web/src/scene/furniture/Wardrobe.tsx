import { useMaterials } from '@/scene/materials/materialsContext';
import { Bar, Block } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Two-door oak wardrobe on a recessed plinth. */
export function Wardrobe({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const plinth = 0.07;
  const front = -d / 2;
  return (
    <group>
      <Block at={[0, 0.02, plinth / 2]} size={[w - 0.04, d - 0.06, plinth]} material={m.oakDark} />
      <Block at={[0, 0, plinth + (h - plinth) / 2]} size={[w, d, h - plinth]} material={m.oak} />
      <Block
        at={[0, front - 0.001, plinth + (h - plinth) / 2]}
        size={[0.006, 0.004, h - plinth - 0.04]}
        material={m.oakDark}
        cast={false}
      />
      {[-1, 1].map((sx) => (
        <Bar
          key={sx}
          from={[sx * 0.05, front - 0.02, h * 0.45]}
          to={[sx * 0.05, front - 0.02, h * 0.62]}
          radius={0.007}
          material={m.chrome}
        />
      ))}
    </group>
  );
}
