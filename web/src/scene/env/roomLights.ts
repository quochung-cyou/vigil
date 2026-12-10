/**
 * Whether a scene needs its per-room ceiling lights at all. Every light
 * costs a lighting evaluation in every pixel of every lit material, even at
 * intensity 0, and the light count cannot change during a session without
 * recompiling every shader. So the decision is made once, from the feed: a
 * replay mounts room lights only if some frame turns them on; a live feed
 * (future frames unknown) always mounts them.
 */
import { useFeedStore } from '@/data/store/feedStore';

/** True when any frame has its room lights on. */
export function anyRoomLight(frames: readonly { roomLight: number }[]): boolean {
  return frames.some((f) => f.roomLight > 0);
}

/** Room lights needed for the current feed (decided once per feed). */
export function useRoomLightsNeeded(): boolean {
  return useFeedStore((s) => anyRoomLight(s.feed?.frames ?? []));
}
