import { describe, expect, it } from 'vitest';
import type { CareEvent, EventKind, Severity } from '@/data/contract';
import type { StateSegment } from '@/data/derive/stateSegments';
import { clusterMarkers, markerEvents, ribbonRects, tonesPresent } from './ribbon';

const segs: StateSegment[] = [
  { state: 'LyingInBed', start: 0, end: 10 },
  { state: 'SittingOnBedEdge', start: 10, end: 12 },
  { state: 'LyingOnFloor', start: 12, end: 12.05 },
];
const x = (t: number) => t * 10;

function ev(t: number, kind: EventKind, severity: Severity = 'Info', residentId = 'r1'): CareEvent {
  return { t, kind, severity, residentId, source: 's', message: kind, state: null };
}

describe('ribbonRects', () => {
  it('leaves a 2 px gap between neighbours and keeps tiny segments visible', () => {
    const rects = ribbonRects(segs, x);
    expect(rects[0]).toMatchObject({ x: 1, width: 98, tone: 'good' });
    expect(rects[1]).toMatchObject({ x: 101, width: 18, tone: 'warning' });
    expect(rects[2]?.width).toBe(1);
    expect(rects[2]?.tone).toBe('critical');
  });

  it('lists the tones present, worst first', () => {
    expect(tonesPresent(segs)).toEqual(['critical', 'warning', 'good']);
  });
});

describe('event markers', () => {
  const events = [
    ev(1, 'StateChanged', 'Alert'),
    ev(5, 'SittingOnBedEdge', 'Alert'),
    ev(5, 'AidOutOfReach', 'Alert'),
    ev(5, 'RobotDispatched'),
    ev(20, 'Fall', 'Alarm'),
    ev(21, 'BedExit', 'Alert', 'r2'),
    ev(40, 'Resolved'),
  ];

  it('keeps raised risks and resolutions for the resident', () => {
    expect(markerEvents(events, 'r1').map((e) => e.kind)).toEqual([
      'SittingOnBedEdge',
      'AidOutOfReach',
      'Fall',
      'Resolved',
    ]);
  });

  it('merges nearby markers with the worst tone', () => {
    const markers = clusterMarkers(markerEvents(events, 'r1'), x, 14);
    expect(markers.map((m) => m.events.length)).toEqual([2, 1, 1]);
    expect(markers[1]?.tone).toBe('critical');
    expect(markers[2]?.tone).toBe('good');
  });
});
