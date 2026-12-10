import { useFrame } from '@react-three/fiber';
import { useRef, type ReactNode } from 'react';
import type { WorldFrame } from '@/data/contract';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { SceneFrameContext } from './sceneFrameContext';

/** Runs before every other per-frame callback (negative priority keeps auto-rendering on). */
const SAMPLE_PRIORITY = -10;

/**
 * Samples the feed once per rendered frame at the playback time, so every
 * scene component reads the same interpolated world without re-rendering React.
 */
export function SceneFrameProvider({ children }: { children: ReactNode }) {
  const ref = useRef<WorldFrame | null>(null);
  const feed = useFeedStore((s) => s.feed);
  useFrame(() => {
    ref.current = feed ? feed.frameAt(usePlaybackStore.getState().t) : null;
  }, SAMPLE_PRIORITY);
  return <SceneFrameContext.Provider value={ref}>{children}</SceneFrameContext.Provider>;
}
