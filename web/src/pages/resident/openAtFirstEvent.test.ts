import { describe, expect, it } from 'vitest';
import type { CareEvent, EventKind, Severity } from '@/data/contract';
import { LEAD_S, openingTime } from './openAtFirstEvent';

const ev = (t: number, kind: EventKind, severity: Severity, residentId = 'r1'): CareEvent => ({
  t,
  kind,
  severity,
  residentId,
  source: 'ceiling-node-1',
  message: kind,
  state: null,
});

describe('where the Resident page opens', () => {
  it('is a little before the resident’s first alert, skipping Info events and other residents', () => {
    const events = [
      ev(5, 'StateChanged', 'Info'),
      ev(40, 'BedExit', 'Alert', 'r2'),
      ev(62, 'SittingOnBedEdge', 'Alert'),
      ev(135, 'Fall', 'Alarm'),
    ];
    expect(openingTime(events, 'r1', 0)).toBe(62 - LEAD_S);
  });

  it('never opens before the recording starts', () => {
    expect(openingTime([ev(3, 'Fall', 'Alarm')], 'r1', 0)).toBe(0);
  });

  it('has no opening time without an alert', () => {
    expect(openingTime([ev(5, 'StateChanged', 'Info')], 'r1', 0)).toBeNull();
  });
});
