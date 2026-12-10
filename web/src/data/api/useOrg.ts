/**
 * One organisation as the pages read it: its source, its tenant view, the
 * change feed's version, and the reference time durations are measured
 * against.
 */
import { useEffect, useMemo, useState } from 'react';
import { useParams } from 'react-router';
import type { TenantView } from '@/data/contract';
import { useChangeFeed } from './changeFeed';
import { DEMO_SLUG, sourceFor, useSession } from './session';
import type { ApiSource } from './source';
import { useResource } from './useResource';

interface SnapshotManifest {
  nightStart: string;
  nightDurationS: number;
  /** The commit the export ran at (every published manifest records it). */
  commit?: string;
  provenance?: { command: string };
  inputs?: Record<string, string>;
}

export interface Org {
  slug: string;
  source: ApiSource;
  tenant: TenantView | null;
  error: Error | null;
  loading: boolean;
  version: number;
  /** The time "now" means for this organisation (ms since the epoch). */
  now: number;
  /** For the Demo: where its data comes from. */
  snapshot: SnapshotManifest | null;
  reload: () => void;
}

/** The wall clock, ticking every 15 s [D] while `running` (durations on cards). */
function useWallClock(running: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!running) return;
    const id = setInterval(() => setNow(Date.now()), 15_000);
    return () => clearInterval(id);
  }, [running]);
  return now;
}

export function useOrg(slugParam?: string): Org {
  const params = useParams();
  const slug = slugParam ?? params.tenant ?? DEMO_SLUG;
  const checkLive = useSession((s) => s.checkLive);
  useEffect(() => {
    void checkLive();
  }, [checkLive]);
  const source = useMemo(() => sourceFor(slug), [slug]);
  const feed = useChangeFeed(source, slug);
  const tenant = useResource<TenantView>(source, `/api/v1/t/${slug}`, feed.version);
  const manifest = useResource<SnapshotManifest>(source, slug === DEMO_SLUG ? '/manifest' : null);
  const m = manifest.data;
  const wall = useWallClock(slug !== DEMO_SLUG);
  const now = m ? Date.parse(m.nightStart) + m.nightDurationS * 1000 : wall;
  return {
    slug,
    source,
    tenant: tenant.data,
    error: tenant.error,
    loading: tenant.loading,
    version: feed.version,
    now,
    snapshot: m,
    reload: tenant.reload,
  };
}
