import { describe, expect, it } from 'vitest';
import type { CareEvent, EventKind, Severity } from '@/data/contract';
import { eventKey, feedEvents, matchesFilter } from './alarmFilters';
import { eventTone, sourceLabel } from './severity';

function ev(t: number, kind: EventKind, severity: Severity = 'Info', residentId = 'r1'): CareEvent {
  return { t, kind, severity, residentId, source: 'test', message: kind, state: null };
}

const events = [
  ev(1, 'StateChanged'),
  ev(2, 'SittingOnBedEdge', 'Alert'),
  ev(2, 'RobotDispatched'),
  ev(5, 'Fall', 'Alarm'),
  ev(6, 'RobotBreathingCheck', 'Alert'),
  ev(7, 'BedExit', 'Alert', 'r2'),
  ev(9, 'Resolved'),
];

describe('alarm feed filters', () => {
  it('never lists state changes', () => {
    expect(matchesFilter(ev(1, 'StateChanged', 'Alert'), 'all')).toBe(false);
  });

  it('separates raised risks from responses', () => {
    expect(matchesFilter(ev(1, 'Fall', 'Alarm'), 'raised')).toBe(true);
    expect(matchesFilter(ev(1, 'RobotBreathingCheck', 'Alert'), 'raised')).toBe(false);
    expect(matchesFilter(ev(1, 'RobotBreathingCheck', 'Alert'), 'response')).toBe(true);
    expect(matchesFilter(ev(1, 'Fall', 'Alarm'), 'response')).toBe(false);
  });

  it('shows events up to the playback time, newest first', () => {
    const kinds = feedEvents(events, { t: 6, filter: 'all' }).map((e) => e.kind);
    expect(kinds).toEqual(['RobotBreathingCheck', 'Fall', 'RobotDispatched', 'SittingOnBedEdge']);
  });

  it('filters by resident and limits the count', () => {
    expect(feedEvents(events, { t: 10, filter: 'raised', residentId: 'r2' })).toHaveLength(1);
    expect(feedEvents(events, { t: 10, filter: 'all', limit: 2 }).map((e) => e.kind)).toEqual([
      'Resolved',
      'BedExit',
    ]);
  });

  it('gives events with equal times distinct keys', () => {
    expect(eventKey(events[1]!, 0)).not.toBe(eventKey(events[2]!, 1));
  });
});

describe('event tones and sources', () => {
  it('reads resolutions as good and raised risks by severity', () => {
    expect(eventTone(ev(1, 'Resolved'))).toBe('good');
    expect(eventTone(ev(1, 'Fall', 'Alarm'))).toBe('critical');
    expect(eventTone(ev(1, 'BedExit', 'Alert'))).toBe('warning');
    expect(eventTone(ev(1, 'RobotDispatched'))).toBe('neutral');
  });

  it('names the sources', () => {
    expect(sourceLabel('ceiling-node-1')).toBe('Ceiling node');
    expect(sourceLabel('robot')).toBe('Robot');
    expect(sourceLabel('gateway-7')).toBe('gateway-7');
  });
});
