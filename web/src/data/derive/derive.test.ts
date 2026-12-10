import { describe, expect, it } from 'vitest';
import type {
  BreathingSample,
  CareEvent,
  EventKind,
  PersonState,
  Severity,
  WorldFrame,
} from '@/data/contract';
import { breathingStats } from './breathingStats';
import {
  detectedSegments,
  segmentAt,
  segmentsUntil,
  timeInState,
  truthSegments,
} from './stateSegments';

function event(
  t: number,
  kind: EventKind,
  severity: Severity = 'Info',
  state: PersonState | null = null,
  residentId = 'r1',
): CareEvent {
  return { t, kind, severity, residentId, source: 'test', message: kind, state };
}

function frameWith(t: number, state: PersonState | null): WorldFrame {
  const people =
    state === null
      ? []
      : [
          {
            id: 'r1',
            role: 'Resident' as const,
            position: [0, 0] as [number, number],
            yawRad: 0,
            supportHeightM: 0,
            posture: 'Lying' as const,
            truthState: state,
            breathM: 0,
          },
        ];
  return { t, people, objects: [], roomLight: 0, robot: {} as WorldFrame['robot'] };
}

describe('truthSegments', () => {
  it('merges runs of equal state and splits at changes and gaps', () => {
    const states: (PersonState | null)[] = [
      'LyingInBed',
      'LyingInBed',
      'SittingOnBedEdge',
      'SittingOnBedEdge',
      null,
      'InBathroom',
      'InBathroom',
    ];
    const frames = states.map((s, i) => frameWith(i, s));
    expect(truthSegments(frames, 'r1')).toEqual([
      { state: 'LyingInBed', start: 0, end: 2 },
      { state: 'SittingOnBedEdge', start: 2, end: 3 },
      { state: 'InBathroom', start: 5, end: 6 },
    ]);
  });
});

describe('detectedSegments', () => {
  const events = [
    event(10, 'StateChanged', 'Info', 'LyingInBed'),
    event(20, 'SittingOnBedEdge', 'Alert', 'SittingOnBedEdge'),
    event(25, 'RobotDispatched'),
    event(30, 'BedExit', 'Alarm', 'Standing'),
    event(40, 'StateChanged', 'Info', 'Standing'),
    event(35, 'StateChanged', 'Info', 'Walking', 'r2'),
  ].sort((a, b) => a.t - b.t);

  it('runs each detected state to the next one or the end of the range', () => {
    expect(detectedSegments(events, 'r1', { start: 0, end: 60 })).toEqual([
      { state: 'LyingInBed', start: 10, end: 20 },
      { state: 'SittingOnBedEdge', start: 20, end: 30 },
      { state: 'Standing', start: 30, end: 60 },
    ]);
  });

  it('supports lookup and truncation', () => {
    const segs = detectedSegments(events, 'r1', { start: 0, end: 60 });
    expect(segmentAt(segs, 25)?.state).toBe('SittingOnBedEdge');
    expect(segmentAt(segs, 5)).toBeNull();
    expect(segmentsUntil(segs, 25)).toEqual([
      { state: 'LyingInBed', start: 10, end: 20 },
      { state: 'SittingOnBedEdge', start: 20, end: 25 },
    ]);
    expect(timeInState(segs).get('Standing')).toBe(30);
  });
});

describe('breathingStats', () => {
  const sample = (rate: number, truth: number, snr: number, d: number): BreathingSample => ({
    t: 0,
    residentId: 'r1',
    source: 'radar',
    rateBpm: rate,
    truthBpm: truth,
    quality: 0.8,
    distanceM: d,
    snrDb: snr,
  });

  it('computes bias, MAE and RMSE', () => {
    const stats = breathingStats([sample(15, 14, 20, 1), sample(13, 14, 10, 2)]);
    expect(stats).toMatchObject({ count: 2, biasBpm: 0, meanAbsErrorBpm: 1, rmseBpm: 1 });
    expect(stats?.meanSnrDb).toBe(15);
    expect(stats?.minDistanceM).toBe(1);
    expect(stats?.maxDistanceM).toBe(2);
  });

  it('is null for no samples', () => {
    expect(breathingStats([])).toBeNull();
  });
});
