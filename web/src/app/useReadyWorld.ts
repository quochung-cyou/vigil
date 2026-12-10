import type { StaticWorld } from '@/data/feeds/Feed';
import { useFeedStore } from '@/data/store/feedStore';

/** The world inside a <FeedGate>. Throws if used outside one (a programming error). */
export function useReadyWorld(): StaticWorld {
  const world = useFeedStore((s) => s.world);
  if (!world) throw new Error('useReadyWorld() must be used inside <FeedGate>.');
  return world;
}
