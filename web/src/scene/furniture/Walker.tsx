import { useMemo } from 'react';
import { useMaterials } from '@/scene/materials/materialsContext';
import { StaticBatch } from '@/scene/parts/batch';
import { Ball, Bar } from '@/scene/parts/primitives';
import type { ModelProps } from './modelProps';
import { walkerPartsCanonical } from './walkerParts';

/**
 * The four-legged walker the IR renderer draws (vigil-optics `walker_parts`,
 * shared through walkerSpec.json): two side frames, front legs on wheels,
 * rear legs to the floor, foam grips forward from the rear post tops, a front
 * cross bar. The user stands at the back (+y in the canonical frame) holding
 * the grips. Parts are merged into one mesh per material by a local
 * StaticBatch that moves with the walker.
 */
export function Walker({ w, d, h }: ModelProps) {
  const m = useMaterials();
  const parts = useMemo(() => walkerPartsCanonical(w, d, h), [w, d, h]);
  return (
    <StaticBatch version={`${w}|${d}|${h}`}>
      {parts.map((p, i) => {
        const material = p.kind === 'frame' ? m.darkMetal : m.rubber;
        return (
          <group key={i}>
            <Bar from={p.a} to={p.b} radius={p.r} material={material} />
            {p.kind === 'grip' ? (
              <>
                <Ball at={p.a} radius={p.r} material={material} />
                <Ball at={p.b} radius={p.r} material={material} />
              </>
            ) : null}
          </group>
        );
      })}
    </StaticBatch>
  );
}
