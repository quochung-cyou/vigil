import { useMemo } from 'react';
import { useFeedStore } from '@/data/store/feedStore';
import { castKey, castOf, parseCastKey, type CastMember } from './cast';

/** Everyone the feed has seen; re-renders only when someone new appears (live feeds). */
export function usePeopleCast(): CastMember[] {
  const key = useFeedStore((s) => castKey(castOf(s.feed?.frames ?? [])));
  return useMemo(() => parseCastKey(key), [key]);
}
