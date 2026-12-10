import { createContext, useContext, type MutableRefObject } from 'react';
import type { WorldFrame } from '@/data/contract';

/** The interpolated world for the frame being rendered (updated before other useFrame callbacks). */
export type SceneFrameRef = MutableRefObject<WorldFrame | null>;

export const SceneFrameContext = createContext<SceneFrameRef | null>(null);

/** Read `ref.current` inside useFrame; it is null until the feed has frames. */
export function useSceneFrame(): SceneFrameRef {
  const ref = useContext(SceneFrameContext);
  if (!ref) throw new Error('useSceneFrame() must be used inside <SceneFrameProvider>.');
  return ref;
}
