import { describe, expect, it } from 'vitest';
import type { BreathingSample, CareEvent, EventKind, Severity } from '@/data/contract';
import type { StateSegment } from '@/data/derive/stateSegments';
import { raise, recordedEpisode } from '@/test/episodes';
import { familySummary } from './familySummary';

function ev(t: number, kind: EventKind, severity: Severity = 'Info', residentId = 'r1'): CareEvent {
  return { t, kind, severity, residentId, source: 's', message: kind, state: null };
}

function breath(t: number, rate: number, residentId = 'r1'): BreathingSample {
  return {
    t,
    residentId,
    source: 'x',
    rateBpm: rate,
    truthBpm: rate,
    quality: 10,
    distanceM: 1,
    snrDb: 20,
  };
}

const segments: StateSegment[] = [
  { state: 'LyingInBed', start: 0, end: 55 },
  { state: 'SittingInBed', start: 55, end: 62 },
  { state: 'SittingOnBedEdge', start: 62, end: 76 },
  { state: 'WalkingWithAid', start: 76, end: 137 },
  { state: 'LyingOnFloor', start: 137, end: 190 },
  { state: 'LyingInBed', start: 212, end: 420 },
];

const events = [
  ev(62, 'SittingOnBedEdge', 'Alert'),
  ev(75, 'RobotBroughtAid'),
  ev(76, 'BedExit', 'Alert'),
  ev(137, 'Fall', 'Alarm'),
  ev(141, 'RobotArrived'),
  ev(186, 'StaffArrived'),
  ev(212, 'Resolved'),
  ev(300, 'BedExit', 'Alert', 'someone-else'),
];

// The room node's record of the same night: the fall at 137, the carer with the resident at 186.
const fell = [raise(62, 'SittingOnBedEdge'), raise(76, 'BedExit'), raise(137, 'Fall', 'Alarm')];
const episodes = [
  recordedEpisode(fell, { residentId: 'r1', arrivedT: 186, resolvedT: 212 }),
  recordedEpisode([raise(100, 'Fall', 'Alarm')], { residentId: 'someone-else', arrivedT: 101 }),
];

describe('familySummary', () => {
  const summary = familySummary({
    residentId: 'r1',
    segments,
    events,
    episodes,
    breathing: [breath(30, 13.5), breath(171, 22), breath(250, 15), breath(260, 30, 'r2')],
    range: { start: 0, end: 420 },
  });

  it('adds up time in bed and resting from the segments', () => {
    expect(summary.inBedS).toBe(55 + 7 + 208);
    expect(summary.restingS).toBe(55 + 208);
    expect(summary.endedInBed).toBe(true);
  });

  it('counts what happened, for this resident only', () => {
    expect(summary).toMatchObject({ bedExits: 1, robotHelps: 2, staffVisits: 1, falls: 1 });
  });

  it('measures how fast help arrived after the fall, from the recorded episode', () => {
    expect(summary.fallHelpS).toBe(49);
  });

  it('reports the breathing range and the coverage', () => {
    expect(summary.breathing).toEqual({ minBpm: 13.5, maxBpm: 22 });
    expect(summary.coverage).toBe('episode');
    expect(summary.coveredS).toBe(420);
  });

  it('handles a quiet period', () => {
    const quiet = familySummary({
      residentId: 'r1',
      segments: [],
      events: [],
      episodes: [],
      breathing: [],
      range: { start: 0, end: 86400 },
    });
    expect(quiet).toMatchObject({ coverage: 'day', falls: 0, fallHelpS: null, breathing: null });
    expect(quiet.endedInBed).toBe(false);
  });
});
