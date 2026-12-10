import { useMaterials } from '@/scene/materials/materialsContext';
import { Post, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Oak dining chair with a fabric seat pad and a curved-feel back rail. */
export function DiningChair({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const seatZ = 0.46;
  const lx = w / 2 - 0.04;
  const ly = d / 2 - 0.04;
  return (
    <group>
      <SoftBlock
        at={[0, 0, seatZ]}
        size={[w - 0.02, d - 0.02, 0.035]}
        radius={0.01}
        material={m.oak}
      />
      <SoftBlock
        at={[0, -0.01, seatZ + 0.03]}
        size={[w - 0.08, d - 0.1, 0.03]}
        radius={0.012}
        material={m.fabric}
      />
      <SoftBlock
        at={[0, d / 2 - 0.025, h - 0.11]}
        size={[w - 0.02, 0.03, 0.16]}
        radius={0.01}
        material={m.oak}
      />
      {[-1, 1].map((sx) => (
        <Post
          key={`b${sx}`}
          at={[sx * lx, ly]}
          z0={0}
          z1={h - 0.03}
          radius={0.017}
          material={m.oak}
        />
      ))}
      {[-1, 1].map((sx) => (
        <Post
          key={`f${sx}`}
          at={[sx * lx, -ly]}
          z0={0}
          z1={seatZ - 0.02}
          radius={0.017}
          material={m.oak}
        />
      ))}
    </group>
  );
}
