/**
 * Frames for a device view on an on-demand canvas (SceneCanvas frameloop="demand"):
 * continuously while the pointer is on the stage (orbiting and its damping, hover),
 * and one frame when the selection changes (a new height's map, a new path's
 * opacities, which the line materials take without a React prop change).
 */
import { useEffect } from 'react';
import { useThree } from '@react-three/fiber';
import { useRenderWhile } from '@/scene/frame/useRenderWhile';

export interface DemandFramesProps {
  /** The pointer is on the stage. */
  active: boolean;
  /** Whatever the view shows; a change renders a frame. */
  selection: number;
}

export function DemandFrames({ active, selection }: DemandFramesProps) {
  const invalidate = useThree((s) => s.invalidate);
  useRenderWhile(active);
  useEffect(() => invalidate(), [selection, invalidate]);
  return null;
}
