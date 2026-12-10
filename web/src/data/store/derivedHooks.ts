/**
 * Memoised analytics over the feed (state segments, breathing) for React components. Alarm
 * episodes are not derived: they are the room node's records (`useEpisodes`, data/home/episodes).
 */
import { useMemo } from 'react';
import type { BreathingSample } from '@/data/contract';
import { samplesFor } from '@/data/derive/breathingStats';
import { detectedSegments, truthSegments, type StateSegment } from '@/data/derive/stateSegments';
import { useFeedStore } from './feedStore';
import { useBreathing, useEvents } from './hooks';

/** Ground-truth state segments of a person over every frame held. */
export function useTruthSegments(personId: string | null): StateSegment[] {
  const feed = useFeedStore((s) => s.feed);
  const range = useFeedStore((s) => s.range);
  return useMemo(
    () => (feed && personId ? truthSegments(feed.frames, personId) : []),
    // `range` is the change key for the frames a feed holds.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [feed, personId, range],
  );
}

/** State segments as detected by the system (care events carrying a state). */
export function useDetectedSegments(residentId: string | null): StateSegment[] {
  const events = useEvents();
  const range = useFeedStore((s) => s.range);
  return useMemo(
    () => (residentId ? detectedSegments(events, residentId, range) : []),
    [events, residentId, range],
  );
}

export function useBreathingFor(residentId: string | null): BreathingSample[] {
  const breathing = useBreathing();
  return useMemo(
    () => (residentId ? samplesFor(breathing, residentId) : []),
    [breathing, residentId],
  );
}
