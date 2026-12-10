import { describe, expect, it } from 'vitest';
import { CONTRACT_VERSION, type DayRecording, type StateSpan } from '@/data/contract';
import { dayChapters } from './chapters';
import { activityAt, daylight, spanAt, sunAngle, timeInSpan, visitsAt } from './daySelectors';
import { parseDay } from './parseDay';

const span = (startS: number, endS: number, state: StateSpan['state']): StateSpan => ({
  startS,
  endS,
  state,
  asleep: state === 'LyingInBed',
  room: 'bedroom',
});

function day(): DayRecording {
  return {
    meta: {
      contractVersion: CONTRACT_VERSION,
      id: 'd',
      title: 'Day',
      dayLabel: 'Day 1',
      startClockS: 0,
      endClockS: 86400,
      generator: 'test',
      physicsNotes: [],
    },
    layout: {
      name: 'flat',
      ceilingHeightM: 2.4,
      rooms: [],
      walls: [],
      openings: [],
      furniture: [],
      zones: [],
    },
    wardName: 'Ward',
    rooms: [{ id: 'room-1', name: 'Room 1', residentIds: ['r1'] }],
    residents: [
      {
        info: {
          id: 'r1',
          displayName: 'R1',
          room: 'room-1',
          usesWalkingAid: true,
          fallRisk: 'High',
        },
        timeline: [span(7000, 86400, 'SittingInChair'), span(0, 7000, 'LyingInBed')],
        breathing: [],
        events: [
          {
            t: 7100,
            kind: 'Fall',
            severity: 'Alarm',
            residentId: 'r1',
            source: 'x',
            message: 'Fall',
            state: null,
          },
          {
            t: 7200,
            kind: 'StateChanged',
            severity: 'Info',
            residentId: 'r1',
            source: 'x',
            message: 's',
            state: null,
          },
        ],
        sleep: {
          windowStartS: 75600,
          windowEndS: 25200,
          timeInBedS: 1,
          timeAsleepS: 1,
          wakeUps: 0,
          bedExits: 0,
          efficiency: 1,
          meanBreathingBpm: 14,
        },
        mobility: {
          walkingS: 0,
          walkingDistanceM: 0,
          meanWalkingSpeedMS: 0,
          sitToStandCount: 0,
          usesAidFraction: 1,
        },
      },
    ],
    visits: [{ startS: 7150, endS: 7300, residentId: 'r1', kind: 'AlarmResponse', who: 'staff-1' }],
    robot: [
      { startS: 0, endS: 7050, mode: 'Docked', residentId: 'r1', note: 'Charging' },
      { startS: 7050, endS: 7200, mode: 'Responding', residentId: 'r1', note: 'Fall response' },
    ],
    episodes: [
      {
        id: 'night',
        title: 'Night',
        residentId: 'r1',
        startClockS: 7000,
        durationS: 420,
        file: 'recordings/x.json',
        summary: '',
      },
    ],
  };
}

describe('parseDay', () => {
  it('validates and sorts the timelines', () => {
    const d = parseDay(day());
    expect(d.residents[0]?.timeline.map((s) => s.startS)).toEqual([0, 7000]);
  });

  it('rejects another contract version and missing sections', () => {
    expect(() => parseDay({ ...day(), meta: { ...day().meta, contractVersion: 99 } })).toThrow(
      /version 99/,
    );
    expect(() => parseDay({ ...day(), visits: undefined })).toThrow(/"visits"/);
  });
});

describe('day selectors', () => {
  const d = parseDay(day());
  const timeline = d.residents[0]!.timeline;

  it('finds the span at a clock time and how long it has lasted', () => {
    expect(spanAt(timeline, 100)?.state).toBe('LyingInBed');
    expect(spanAt(timeline, 7000)?.state).toBe('SittingInChair');
    expect(timeInSpan(spanAt(timeline, 7100)!, 7100)).toBe(100);
    expect(spanAt(timeline, 90000)).toBeNull();
  });

  it('finds robot activity and visits', () => {
    expect(activityAt(d.robot, 7100)?.mode).toBe('Responding');
    expect(visitsAt(d.visits, 7200, 'r1')).toHaveLength(1);
    expect(visitsAt(d.visits, 7200, 'r2')).toHaveLength(0);
  });

  it('has a dark night and a bright midday, with the sun rising at six', () => {
    expect(daylight(2 * 3600)).toBe(0);
    expect(daylight(13 * 3600)).toBe(1);
    expect(daylight(19 * 3600)).toBeGreaterThan(0);
    expect(daylight(19 * 3600)).toBeLessThan(1);
    expect(sunAngle(6 * 3600)).toBeCloseTo(0);
    expect(sunAngle(12 * 3600)).toBeCloseTo(Math.PI / 2);
  });
});

describe('dayChapters', () => {
  it('lists episodes, visits, non-docked robot activity and raised events in time order', () => {
    const chapters = dayChapters(parseDay(day()));
    expect(chapters.map((c) => c.kind)).toEqual(['episode', 'robot', 'alarm', 'visit']);
    expect(chapters[0]?.episodeId).toBe('night');
    expect(chapters.find((c) => c.kind === 'visit')?.label).toBe('Alarm response');
    expect(dayChapters(parseDay(day()), 'other')).toEqual([]);
  });
});
