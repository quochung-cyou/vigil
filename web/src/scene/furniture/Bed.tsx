/** Hospital-style care bed: castor frame, mattress, oak head/foot boards, half side rails. */
import { useMaterials } from '@/scene/materials/materialsContext';
import { Ball, Bar, Block, Post, SoftBlock } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';

/** Mattress top height when the footprint height is the mattress height. */
const MATTRESS_T = 0.17;

export function Bed({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const top = Math.min(h, 0.6);
  const frameZ = top - MATTRESS_T - 0.04;
  const legX = w / 2 - 0.06;
  const legY = d / 2 - 0.09;
  const railX = w / 2 + 0.012;
  const railZ = top + 0.16;
  return (
    <group>
      <Block at={[0, 0, frameZ]} size={[w - 0.05, d - 0.08, 0.05]} material={m.darkMetal} />
      {[-1, 1].flatMap((sx) =>
        [-1, 1].map((sy) => (
          <group key={`${sx}${sy}`}>
            <Post
              at={[sx * legX, sy * legY]}
              z0={0.07}
              z1={frameZ}
              radius={0.022}
              material={m.metal}
            />
            <Ball at={[sx * legX, sy * legY, 0.045]} radius={0.045} material={m.rubber} />
          </group>
        )),
      )}
      <SoftBlock
        at={[0, 0, top - MATTRESS_T / 2]}
        size={[w - 0.07, d - 0.12, MATTRESS_T]}
        radius={0.05}
        material={m.linen}
      />
      <SoftBlock
        at={[0, d / 2 - 0.025, top + 0.12]}
        size={[w + 0.02, 0.05, 0.82]}
        radius={0.02}
        material={m.oak}
      />
      <SoftBlock
        at={[0, -d / 2 + 0.025, top - 0.04]}
        size={[w + 0.02, 0.05, 0.5]}
        radius={0.02}
        material={m.oak}
      />
      <SoftBlock
        at={[0, d / 2 - 0.27, top + 0.045]}
        size={[w * 0.62, 0.3, 0.09]}
        radius={0.04}
        material={m.offWhite}
      />
      <SoftBlock
        at={[0, -d * 0.13, top + 0.012]}
        size={[w - 0.02, d * 0.6, 0.035]}
        radius={0.015}
        material={m.blanket}
      />
      {[-1, 1].map((sx) => (
        <group key={sx}>
          <Bar
            from={[sx * railX, 0.02, railZ]}
            to={[sx * railX, d / 2 - 0.16, railZ]}
            radius={0.011}
            material={m.metal}
          />
          <Bar
            from={[sx * railX, 0.02, railZ - 0.11]}
            to={[sx * railX, d / 2 - 0.16, railZ - 0.11]}
            radius={0.008}
            material={m.metal}
          />
          <Post
            at={[sx * railX, 0.04]}
            z0={top - 0.06}
            z1={railZ}
            radius={0.009}
            material={m.metal}
          />
          <Post
            at={[sx * railX, d / 2 - 0.18]}
            z0={top - 0.06}
            z1={railZ}
            radius={0.009}
            material={m.metal}
          />
        </group>
      ))}
    </group>
  );
}
