import { describe, expect, it } from 'vitest';
import type {
  ApartmentSummary,
  CareEvent,
  HomeNightLog,
  WingApartment,
  WingRecording,
} from '@/data/contract';
import { falseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { falseAlerts } from './falseAlerts';

const NODE = 'ceiling-node-1';

function alert(
  t: number,
  kind: CareEvent['kind'],
  source = NODE,
  severity: CareEvent['severity'] = 'Alert',
): CareEvent {
  return { t, kind, severity, residentId: 'resident-1', source, message: kind, state: null };
}

/**
 * One apartment's night as the wing and the night log publish it: a bed
 * exit the scoring detected (its float time, 108.69999, against the file's
 * rounded 108.7) and a walk without the aid it matched to no true event.
 */
function night(falseCount: number) {
  const events = [
    alert(108.7, 'BedExit'),
    alert(169.1, 'RobotDepthCheck', 'robot-1'),
    alert(292.7, 'WalkingWithoutAid', NODE, 'Alarm'),
  ];
  const summary = {
    apartmentId: 'apt-1',
    detection: [{ kind: 'BedExit', trueT: 107.6, detectedT: 108.69999, timeToDetectS: 1.09999 }],
    falseAlerts: falseCount,
  } as unknown as ApartmentSummary;
  const apartment = { id: 'apt-1', ceilingNodeId: NODE } as WingApartment;
  const wing = {
    meta: { id: 'wing_night', startClockS: 7200, durationS: 1080 },
    apartments: [apartment],
    events: events.map((event) => ({ apartmentId: 'apt-1', event })),
    summaries: [summary],
  } as unknown as WingRecording;
  const log = {
    runId: 'wing_night',
    startClockS: 7200,
    durationS: 1080,
    apartments: [
      {
        apartmentId: 'apt-1',
        truth: {
          states: [
            { t: 0, state: 'LyingInBed' },
            { t: 107.6, state: 'Standing' },
            { t: 286.16, state: 'WalkingWithAid' },
            { t: 293.07, state: 'SittingOnBedEdge' },
          ],
          referenceAlerts: [{ t: 107.6, kind: 'BedExit' }],
        },
      },
    ],
  } as unknown as HomeNightLog;
  return { wing, log, events };
}

describe('false alerts, read back from the scoring', () => {
  it('marks the alert no detected true event names, and not the detected one', () => {
    const { wing, log, events } = night(1);
    const v = falseAlerts(wing, log);
    expect(v.problems).toEqual([]);
    expect(v.alerts.map((a) => [a.apartmentId, a.event.kind, a.event.t, a.truthState])).toEqual([
      ['apt-1', 'WalkingWithoutAid', 292.7, 'WalkingWithAid'],
    ]);
    const [bedExit, robot, walk] = events;
    expect(v.of('wing_night', bedExit!)).toBeNull();
    // The robot's alert is not a room-node alert: the scoring does not judge it.
    expect(v.of('wing_night', robot!)).toBeNull();
    expect(v.of('wing_night', walk!)?.truthState).toBe('WalkingWithAid');
    // The apartment's own recording holds the same tick as a float.
    expect(v.of('wing_night_apt-1', { ...walk!, t: 292.69998 })?.event.t).toBe(292.7);
    // Another run, or another apartment's recording, is not this night's.
    expect(v.of('wing_routine_n03', walk!)).toBeNull();
    expect(v.of('wing_night_apt-2', walk!)).toBeNull();
    expect(v.of('wing_night', { ...walk!, t: 293.7 })).toBeNull();
  });

  it('words the mark from the truth, and says it is the simulation check', () => {
    const { wing, log, events } = night(1);
    const of = falseAlertOf(falseAlerts(wing, log), 'wing_night');
    expect(of(events[0]!)).toBeNull();
    expect(of(events[2]!)).toEqual({
      mark: "False alert (simulation's check): walking with aid",
      reason:
        "The simulation's check, not the product's: the night's scoring matched no true " +
        "'Walking without aid' event to this alert. The simulation's truth at 292.7 s: " +
        'walking with the walking aid.',
    });
  });

  it('marks nothing, and says why, when the count is not the scoring count', () => {
    const { wing, log, events } = night(0);
    const v = falseAlerts(wing, log);
    expect(v.problems).toEqual([
      'apt-1: 1 room-node alerts match no detected true event, the scoring counts 0 false',
    ]);
    expect(v.alerts).toEqual([]);
    expect(events.map((e) => v.of('wing_night', e))).toEqual([null, null, null]);
  });

  it('marks nothing when a detection names no alert, or the log is another run', () => {
    const { wing, log } = night(1);
    const moved: WingRecording = {
      ...wing,
      events: wing.events.filter((e) => e.event.kind !== 'BedExit'),
    };
    expect(falseAlerts(moved, log).problems).toEqual([
      'apt-1: the scoring detected BedExit at 108.69999 s, but no room-node alert is there',
    ]);
    expect(falseAlerts(moved, log).alerts).toEqual([]);
    const other: HomeNightLog = { ...log, runId: 'wing_routine_n03' };
    expect(falseAlerts(wing, other).alerts).toEqual([]);
    expect(falseAlerts(wing, other).problems[0]).toMatch(/not the care home recording's run/);
  });
});
