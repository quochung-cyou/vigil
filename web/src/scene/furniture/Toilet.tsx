import { useMaterials } from '@/scene/materials/materialsContext';
import { Ball, Bar, Post, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';
import { Ring } from './Ring';

/** Raised-seat toilet with cistern against the wall and a fold-down grab rail. */
export function Toilet({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const seatZ = 0.46;
  const bowlY = -d / 2 + 0.23;
  const railX = w / 2 + 0.16;
  return (
    <group>
      <SoftBlock
        at={[0, d / 2 - 0.09, h - 0.2]}
        size={[w * 0.95, 0.17, 0.4]}
        radius={0.03}
        material={m.ceramic}
      />
      <Post at={[0, bowlY + 0.08]} z0={0} z1={seatZ - 0.1} radius={w * 0.26} material={m.ceramic} />
      <Ball
        at={[0, bowlY, seatZ - 0.09]}
        radius={w * 0.44}
        stretch={[1, 1.25, 0.42]}
        material={m.ceramic}
      />
      <Ring at={[0, bowlY, seatZ]} radius={w * 0.36} tube={0.025} axis="z" material={m.offWhite} />
      <Bar
        from={[railX, d / 2 - 0.06, 0.78]}
        to={[railX, bowlY - 0.05, 0.78]}
        radius={0.016}
        material={m.chrome}
      />
      <Bar
        from={[railX, bowlY - 0.05, 0.78]}
        to={[railX, bowlY - 0.05, 0.62]}
        radius={0.016}
        material={m.chrome}
      />
    </group>
  );
}
