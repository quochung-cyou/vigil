/**
 * The one place a person of the wing is drawn: the realistic rigged human
 * (scene/people/human, far-view LOD1) posed from the wing frame.
 */
import { useMemo } from 'react';
import type { Role } from '@/data/contract';
import { PosedPerson } from '@/scene/people/PosedPerson';
import { emptyPersonFrame, writePersonFrame } from './wingAdapters';
import { useWingFrame } from './wingFrameContext';

// The characters a night casts are preloaded by HomeScene (preloadHumansFor), not every character here.
export function WingPersonFigure({ id, role }: { id: string; role: Role }) {
  const frame = useWingFrame();
  const out = useMemo(() => emptyPersonFrame(id, role), [id, role]);
  return (
    <PosedPerson
      id={id}
      role={role}
      lod="lod1"
      source={() => {
        const p = frame.current?.people.find((x) => x.id === id);
        return p ? writePersonFrame(p, out) : null;
      }}
    />
  );
}
