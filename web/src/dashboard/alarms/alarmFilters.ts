/**
 * Which care events an alarm feed shows. State changes are left to the state
 * timeline; the feed lists what was raised and how the system responded.
 */
import type { CareEvent, EventKind } from '@/data/contract';
import { countAtOrBefore } from '@/data/timeline/frameIndex';

export type AlarmFilter = 'all' | 'raised' | 'response';

export const ALARM_FILTER_LABEL: Record<AlarmFilter, string> = {
  all: 'All',
  raised: 'Alarms & alerts',
  response: 'Robot & staff',
};

const RESPONSE_KINDS: ReadonlySet<EventKind> = new Set<EventKind>([
  'RobotDispatched',
  'RobotArrived',
  'RobotBroughtAid',
  'RobotBreathingCheck',
  'StaffAcknowledged',
  'StaffArrived',
  'Resolved',
  'RobotDepthCheck',
  'RobotCameraOpened',
  'RobotCameraClosed',
  'AudioCallOpened',
  'AudioCallClosed',
  'RobotStoodDown',
  'RobotSafetyStop',
]);

export function isResponse(event: CareEvent): boolean {
  return RESPONSE_KINDS.has(event.kind);
}

export function matchesFilter(event: CareEvent, filter: AlarmFilter): boolean {
  if (event.kind === 'StateChanged') return false;
  switch (filter) {
    case 'all':
      return true;
    case 'raised':
      return event.severity !== 'Info' && !isResponse(event);
    case 'response':
      return isResponse(event);
  }
}

export interface FeedQuery {
  /** Playback time: only events at or before it are shown. */
  t: number;
  filter: AlarmFilter;
  residentId?: string | null;
  limit?: number;
}

/** Events for the feed, newest first. `events` must be in ascending time. */
export function feedEvents(events: readonly CareEvent[], query: FeedQuery): CareEvent[] {
  const visible = events.slice(0, countAtOrBefore(events, query.t));
  const out: CareEvent[] = [];
  for (let i = visible.length - 1; i >= 0; i--) {
    const e = visible[i] as CareEvent;
    if (query.residentId && e.residentId !== query.residentId) continue;
    if (!matchesFilter(e, query.filter)) continue;
    out.push(e);
    if (query.limit !== undefined && out.length >= query.limit) break;
  }
  return out;
}

/** Stable React key for an event (several events can share a timestamp). */
export function eventKey(event: CareEvent, index: number): string {
  return `${event.t.toFixed(2)}:${event.kind}:${event.residentId}:${index}`;
}
