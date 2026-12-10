import { useMemo } from 'react';
import { useFrameSelector } from '@/data/store/hooks';
import { castKey, castOf, parseCastKey, type CastMember } from './cast';

export type RosterEntry = CastMember;

/** People in the current frame; re-renders only when someone enters or leaves. */
export function usePeopleRoster(): RosterEntry[] {
  const key = useFrameSelector((frame) => castKey(castOf(frame ? [frame] : [])));
  return useMemo(() => parseCastKey(key), [key]);
}
