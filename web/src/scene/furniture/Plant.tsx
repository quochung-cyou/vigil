import { useMemo } from 'react';
import { useMaterials } from '@/scene/materials/materialsContext';
import { Ball, Bar, Post } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';
import { plantLeaves } from './plantLeaves';

/** Potted foliage plant. */
export function Plant({ w, h }: ModelProps) {
  const m = useMaterials();
  const leaves = useMemo(() => plantLeaves(`plant-${w}-${h}`, w, h), [w, h]);
  const potR = w * 0.3;
  const potTop = Math.min(0.34, h * 0.3);
  return (
    <group>
      <Post at={[0, 0]} z0={0} z1={potTop} radius={potR} material={m.pot} />
      <Post
        at={[0, 0]}
        z0={potTop - 0.01}
        z1={potTop + 0.005}
        radius={potR * 0.92}
        material={m.oakDark}
      />
      {leaves.map((leaf, i) => (
        <group key={i}>
          <Bar from={leaf.stem} to={leaf.at} radius={0.005} material={m.leafDark} cast={false} />
          <Ball
            at={leaf.at}
            radius={leaf.size}
            stretch={[1.6, 0.7, 0.35]}
            material={leaf.dark ? m.leafDark : m.leaf}
          />
        </group>
      ))}
    </group>
  );
}
