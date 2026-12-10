import { createContext, useContext } from 'react';
import type { DoorFrame, WingFrame } from '@/data/contract';
import { useSceneFrame } from './sceneFrameContext';

/**
 * Where a scene reads its door leaves' angles for the frame being rendered
 * (call it inside useFrame). An apartment's scenes take them from the
 * episode frame (`WorldFrame.doors`); the wing overview from the wing frame
 * (`WingFrame.doors`, WingFrameProvider). Undefined: no door state, so no leaf.
 */
export type DoorsSource = () => readonly DoorFrame[] | undefined;

export const DoorsContext = createContext<DoorsSource | null>(null);

/** A wing frame's doors (what the overview's source returns for the frame being rendered). */
export function wingDoors(wing: WingFrame | null): readonly DoorFrame[] | undefined {
  return wing?.doors;
}

/** The scene's door angles: its provider's, else the episode frame's. */
export function useDoors(): DoorsSource {
  const source = useContext(DoorsContext);
  const frame = useSceneFrame();
  return source ?? (() => frame.current?.doors);
}
