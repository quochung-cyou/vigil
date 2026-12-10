import { useFrame, useThree } from '@react-three/fiber';
import { useEffect, useRef } from 'react';

/**
 * Keeps an on-demand canvas (SceneCanvas frameloop="demand") rendering while
 * `active`: a hover glow, a turntable spin, playback. It asks for the next
 * frame from each rendered frame while active and stops asking once it is
 * not, so the canvas goes idle again. Harmless on an 'always' canvas.
 */
export function useRenderWhile(active: boolean): void {
  const invalidate = useThree((s) => s.invalidate);
  const on = useRef(active);
  useEffect(() => {
    on.current = active;
    if (active) invalidate();
  }, [active, invalidate]);
  useFrame(() => {
    if (on.current) invalidate();
  });
}
