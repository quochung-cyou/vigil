/**
 * Samples the wing at the playback time once per rendered frame, before
 * every other per-frame callback, so all wing components read the same
 * interpolated frame without re-rendering React.
 *
 * The shared furniture models also read an episode frame (useSceneFrame)
 * to move movable pieces. The wing has no single-apartment episode frame,
 * so that context is provided empty; the walking aids follow the wing frame
 * instead (WingWalkers). The door leaves (apartment Opening) read their
 * angles from the wing frame (`doors`, by the wing layout's opening ids).
 */
import { useFrame } from '@react-three/fiber';
import { useCallback, useRef, type ReactNode } from 'react';
import type { WingFrame, WorldFrame } from '@/data/contract';
import { usePlaybackStore } from '@/data/store/playbackStore';
import type { WingFeed } from '@/data/home/WingFeed';
import { DoorsContext, type DoorsSource, wingDoors } from '@/scene/frame/doorsContext';
import { SceneFrameContext } from '@/scene/frame/sceneFrameContext';
import { WingFrameContext } from './wingFrameContext';

/** Runs before every other per-frame callback (negative priority keeps auto-rendering on). */
const SAMPLE_PRIORITY = -10;

export function WingFrameProvider({ feed, children }: { feed: WingFeed; children: ReactNode }) {
  const wing = useRef<WingFrame | null>(null);
  const noEpisode = useRef<WorldFrame | null>(null);
  const doors = useCallback<DoorsSource>(() => wingDoors(wing.current), []);
  useFrame(() => {
    wing.current = feed.frameAt(usePlaybackStore.getState().t);
  }, SAMPLE_PRIORITY);
  return (
    <SceneFrameContext.Provider value={noEpisode}>
      <DoorsContext.Provider value={doors}>
        <WingFrameContext.Provider value={wing}>{children}</WingFrameContext.Provider>
      </DoorsContext.Provider>
    </SceneFrameContext.Provider>
  );
}
