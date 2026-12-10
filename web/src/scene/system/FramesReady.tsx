import { useFrame } from '@react-three/fiber';
import { useRef } from 'react';
import { READY_AFTER_FRAMES } from '@/scene/SceneReady';

/**
 * Calls `onReady` once after the canvas has rendered `frames` frames, so a
 * page can mark itself ready (screenshots) only when its 3D is on screen.
 * The default waits one frame past the canvas's own readiness (SceneReady),
 * so the stage loader is gone by then on any renderer, however slow.
 */
export function FramesReady({
  frames = READY_AFTER_FRAMES + 1,
  onReady,
}: {
  frames?: number;
  onReady: () => void;
}) {
  const count = useRef(0);
  useFrame(() => {
    if (count.current > frames) return;
    count.current += 1;
    if (count.current === frames) onReady();
  });
  return null;
}
