/**
 * The beds of an apartment for the duvet (vigil-body `duvet`): provides them
 * to the figures, each of which drapes the bed it is on with the cover its
 * recorded frame carries (./HumanFigure.tsx). Empty beds show no duvet: the
 * recording carries none for them (a scene-level flag would, regen-2).
 */
import { useMemo, type ReactNode } from 'react';
import type { Furniture } from '@/data/contract';
import { BedsContext, bedsOf, type BedsScene } from './beds';

export function Duvets({ furniture, children }: { furniture: readonly Furniture[]; children: ReactNode }) {
  const scene: BedsScene = useMemo(() => {
    const beds = bedsOf(furniture);
    return { beds };
  }, [furniture]);
  return <BedsContext.Provider value={scene}>{children}</BedsContext.Provider>;
}
