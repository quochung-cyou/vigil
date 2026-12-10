import { useMaterials } from '@/scene/materials/materialsContext';
import { Bar, Block, Wheel } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';
import { Ring } from './Ring';

/** Manual wheelchair: large rear wheels with push rims, front castors, sling seat. */
export function Wheelchair({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const R = Math.min(0.31, h * 0.33);
  const wheelX = w / 2 - 0.035;
  const wheelY = d / 2 - R - 0.04;
  const frameX = w / 2 - 0.1;
  const seatZ = 0.5;
  const frontY = -d / 2 + 0.12;
  return (
    <group>
      {[-1, 1].map((sx) => (
        <group key={sx}>
          <Ring
            at={[sx * wheelX, wheelY, R]}
            radius={R - 0.015}
            tube={0.016}
            axis="x"
            material={m.rubber}
          />
          <Ring
            at={[sx * (wheelX + 0.03), wheelY, R]}
            radius={R - 0.05}
            tube={0.006}
            axis="x"
            material={m.chrome}
          />
          <Wheel
            at={[sx * wheelX, wheelY, R]}
            radius={0.035}
            width={0.05}
            axis="x"
            material={m.darkMetal}
          />
          <Wheel
            at={[sx * frameX, frontY, 0.065]}
            radius={0.065}
            width={0.03}
            axis="x"
            material={m.rubber}
          />
          <Bar
            from={[sx * frameX, frontY, 0.13]}
            to={[sx * frameX, frontY, seatZ]}
            radius={0.012}
            material={m.metal}
          />
          <Bar
            from={[sx * frameX, frontY, seatZ]}
            to={[sx * frameX, wheelY + 0.08, seatZ]}
            radius={0.012}
            material={m.metal}
          />
          <Bar
            from={[sx * frameX, wheelY + 0.08, 0.2]}
            to={[sx * frameX, wheelY + 0.12, h - 0.02]}
            radius={0.012}
            material={m.metal}
          />
          <Bar
            from={[sx * frameX, wheelY + 0.12, h - 0.02]}
            to={[sx * frameX, wheelY + 0.24, h - 0.02]}
            radius={0.016}
            material={m.rubber}
          />
          <Bar
            from={[sx * frameX, frontY, seatZ - 0.05]}
            to={[sx * frameX * 0.8, -d / 2 + 0.02, 0.12]}
            radius={0.01}
            material={m.metal}
          />
          <Block
            at={[sx * frameX * 0.6, -d / 2 + 0.06, 0.11]}
            size={[0.16, 0.12, 0.012]}
            material={m.darkMetal}
          />
          <Bar
            from={[sx * (frameX + 0.005), -0.05, seatZ + 0.2]}
            to={[sx * (frameX + 0.005), wheelY, seatZ + 0.2]}
            radius={0.014}
            material={m.rubber}
          />
        </group>
      ))}
      <Block
        at={[0, (frontY + wheelY) / 2 + 0.03, seatZ]}
        size={[2 * frameX, wheelY - frontY, 0.035]}
        material={m.fabricDark}
      />
      <Block
        at={[0, wheelY + 0.1, seatZ + 0.24]}
        size={[2 * frameX, 0.025, 0.4]}
        material={m.fabricDark}
      />
    </group>
  );
}
