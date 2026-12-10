/**
 * Follow a live organisation's change feed (`GET .../changes?after=`):
 * poll every 5 s while the page is visible and every 30 s while it is
 * hidden [D], fetch again at once when more is waiting, and count the
 * changes seen so views read afresh. The snapshot source has no feed (the
 * Demo is a finished night), so its version stays 0.
 *
 * Polling, not a held-open stream: the service runs as serverless
 * functions that share only the database (vigil-cloud live.rs).
 */
import { useEffect, useState } from 'react';
import type { ChangeFeed, LiveMessage } from '@/data/contract';
import type { ApiSource } from './source';

export const POLL_VISIBLE_MS = 5000;
export const POLL_HIDDEN_MS = 30000;

export interface FeedState {
  /** Changes seen since the page opened (use as a cache version). */
  version: number;
  /** The newest messages (most recent last), at most 50. */
  recent: readonly LiveMessage[];
  error: string | null;
}

export function useChangeFeed(source: ApiSource, tenant: string): FeedState {
  const [state, setState] = useState<FeedState>({ version: 0, recent: [], error: null });
  useEffect(() => {
    if (source.kind !== 'live') return;
    let cursor = 0;
    let first = true;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let stopped = false;
    const schedule = (ms: number) => {
      if (!stopped) timer = setTimeout(poll, ms);
    };
    const poll = async () => {
      try {
        const feed = await source.get<ChangeFeed>(`/api/v1/t/${tenant}/changes?after=${cursor}`);
        cursor = feed.cursor;
        const changed = feed.reload || feed.messages.length > 0;
        // The first poll only finds the cursor: the views were just read.
        if (changed && !first) {
          setState((s) => ({
            version: s.version + 1,
            recent: [...s.recent, ...feed.messages].slice(-50),
            error: null,
          }));
        }
        first = false;
        schedule(feed.more ? 0 : document.hidden ? POLL_HIDDEN_MS : POLL_VISIBLE_MS);
      } catch (e) {
        setState((s) => ({ ...s, error: e instanceof Error ? e.message : String(e) }));
        schedule(POLL_HIDDEN_MS);
      }
    };
    void poll();
    const wake = () => {
      if (!document.hidden && timer) {
        clearTimeout(timer);
        void poll();
      }
    };
    document.addEventListener('visibilitychange', wake);
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
      document.removeEventListener('visibilitychange', wake);
    };
  }, [source, tenant]);
  return state;
}
