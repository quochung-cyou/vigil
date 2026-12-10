import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';

/** Frames rendered before the canvas reports itself ready (shaders compiled, camera settled). */
export const READY_AFTER_FRAMES = 45;

/**
 * Counts rendered frames and reports once the scene has been on screen for a
 * while, so captures and tests know it is ready (the canvas wrapper then
 * carries `data-scene-ready="true"`).
 */
export function SceneReady({ onReady }: { onReady: () => void }) {
  const frames = useRef(0);
  useFrame(() => {
    if (frames.current > READY_AFTER_FRAMES) return;
    frames.current += 1;
    if (frames.current === READY_AFTER_FRAMES) onReady();
  });
  return null;
}
