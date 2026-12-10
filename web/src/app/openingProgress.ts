import type { loadSummary } from '@/data/load/loadProgress';

/**
 * What the page-opening hairline (RouteProgress) shows: hidden, a sweep (no
 * byte count to go by: a route's code loading, or a download without
 * Content-Length), or the fraction of the known bytes received.
 */
export function openingProgress(
  navigating: boolean,
  summary: ReturnType<typeof loadSummary>,
): { visible: boolean; fraction: number | null } {
  const loading = summary.phase === 'download' || summary.phase === 'parse';
  if (!navigating && !loading) return { visible: false, fraction: null };
  if (navigating || summary.total === null) return { visible: true, fraction: null };
  if (summary.phase === 'parse') return { visible: true, fraction: 1 };
  return { visible: true, fraction: Math.min(1, summary.loaded / Math.max(1, summary.total)) };
}
