import { createContext, useContext, type MutableRefObject } from 'react';
import type { WingFrame } from '@/data/contract';

/** The interpolated wing for the frame being rendered (updated before other useFrame callbacks). */
export type WingFrameRef = MutableRefObject<WingFrame | null>;

export const WingFrameContext = createContext<WingFrameRef | null>(null);

/** Read `ref.current` inside useFrame; it is null until the wing is loaded. */
export function useWingFrame(): WingFrameRef {
  const ref = useContext(WingFrameContext);
  if (!ref) throw new Error('useWingFrame() must be used inside <WingFrameProvider>.');
  return ref;
}
