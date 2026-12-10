import { describe, expect, it } from 'vitest';
import {
  CONTRACT_VERSION,
  type CareEvent,
  type WingFrame,
  type WingPerson,
  type WingRecording,
} from '@/data/contract';
import { RecordingError } from '@/data/feeds/recordingErrors';
import { parseWing } from './parseWing';
import { raise, recordedEpisode } from '@/test/episodes';
import { headlineAt, homeEpisodes, mostUrgentAt } from './episodes';
import {
  apartmentPolygons,
  boundsOf,
  detectionSummary,
  homeDetection,
  postureSourceKind,
  wingCareEvents,
  wingTimeline,
} from './wingDerive';
import { sampleWingFrame } from './wingFrames';
import { jsonAsset } from '@/test/fixtures';
import { WingFeed } from './WingFeed';
import wingNightUrl from '../../../public/recordings/wing_night.json.gz?inline';

const wingNight: unknown = await jsonAsset(wingNightUrl);

function person(over: Partial<WingPerson> = {}): WingPerson {
  return {
    id: 'resident-1',
    role: 'Resident',
    apartmentId: 'apt-1',
    position: [1, 1],
    yawRad: 0,
    posture: 'Lying',
    supportHeightM: 0.55,
    truthState: 'LyingInBed',
    perceivedState: 'LyingInBed',
    ...over,
  };
}

function frame(t: number, people: WingPerson[]): WingFrame {
  return { t, people, robots: [], objects: [] };
}

function event(t: number, kind: CareEvent['kind'], severity: CareEvent['severity']): CareEvent {
  return {
    t,
    kind,
    severity,
    residentId: 'resident-1',
    source: 'ceiling-node-1',
    message: kind,
  } as CareEvent;
}

function minimalWing(): Record<string, unknown> {
  return {
    meta: {
      contractVersion: CONTRACT_VERSION,
      startClockS: 7200,
      durationS: 2,
      frameRateHz: 2,
      postureSource: 'camera perception (vigil-perception INT8)',
    },
    layout: { rooms: [], walls: [], openings: [], furniture: [], zones: [] },
    robot: {},
    spaces: [],
    apartments: [
      {
        id: 'apt-1',
        number: 1,
        name: 'Room 1',
        residentId: 'resident-1',
        robotId: 'robot-1',
        ceilingNodeId: 'ceiling-node-1',
        origin: [0, 0],
        yawRad: 0,
        door: [8, 1],
        bed: [1, 2],
        dock: [0.5, 1.7],
      },
    ],
    residents: [],
    staff: [],
    visits: [],
    summaries: [],
    frames: [frame(0, [person()]), frame(0.5, [person()]), frame(1, [person()])],
    events: [
      { apartmentId: 'apt-1', event: event(1, 'Resolved', 'Info') },
      { apartmentId: 'apt-1', event: event(0.5, 'Fall', 'Alarm') },
    ],
    breathing: [],
    episodes: [recordedEpisode([raise(0.5, 'Fall', 'Alarm')], { resolvedT: 1 })],
  };
}

describe('parseWing', () => {
  it('accepts a wing and sorts its events', () => {
    const w = parseWing(minimalWing());
    expect(w.events.map((e) => e.event.t)).toEqual([0.5, 1]);
  });

  it('rejects another contract version and missing sections with RecordingError', () => {
    const v = minimalWing();
    (v.meta as Record<string, unknown>).contractVersion = CONTRACT_VERSION + 1;
    expect(() => parseWing(v)).toThrow(RecordingError);
    const m = minimalWing();
    delete m.summaries;
    expect(() => parseWing(m)).toThrow(/summaries/);
    const f = minimalWing();
    f.frames = [];
    expect(() => parseWing(f)).toThrow(/no frames/);
  });
});

describe('sampleWingFrame', () => {
  const a = frame(0, [person({ position: [0, 0], yawRad: 0, truthState: 'Walking' })]);
  const b = frame(1, [person({ position: [0.5, 0], yawRad: Math.PI / 2, truthState: 'Standing' })]);

  it('lerps positions and headings, holds discrete states', () => {
    const mid = sampleWingFrame([a, b], 0.5) as WingFrame;
    const p = mid.people[0] as WingPerson;
    expect(p.position[0]).toBeCloseTo(0.25);
    expect(p.yawRad).toBeCloseTo(Math.PI / 4);
    expect(p.truthState).toBe('Walking');
    expect(mid.t).toBeCloseTo(0.5);
  });

  it('does not slide someone who jumped (teleport) and clamps outside the recording', () => {
    const far = frame(1, [person({ position: [5, 0] })]);
    const mid = sampleWingFrame([a, far], 0.5) as WingFrame;
    expect((mid.people[0] as WingPerson).position).toEqual([0, 0]);
    expect(sampleWingFrame([a, b], -3)).toBe(a);
    expect(sampleWingFrame([a, b], 99)).toBe(b);
    expect(sampleWingFrame([], 0)).toBeNull();
  });
});

describe('WingFeed', () => {
  it('loads once and caches a frame per time', async () => {
    let fetches = 0;
    const feed = new WingFeed('/wing.json', () => {
      fetches += 1;
      return Promise.resolve(new Response(JSON.stringify(minimalWing())));
    });
    await Promise.all([feed.load(), feed.load()]);
    expect(fetches).toBe(1);
    expect(feed.status).toBe('ready');
    expect(feed.timeRange).toEqual({ start: 0, end: 1 });
    expect(feed.frameAt(0.25)).toBe(feed.frameAt(0.25));
  });
});

describe('wing derive', () => {
  const w = parseWing(minimalWing());
  const e = homeEpisodes(w);

  it('builds the playback timeline without state-change marks', () => {
    const tl = wingTimeline(w);
    expect(tl.range).toEqual({ start: 0, end: 1 });
    expect(tl.startClockS).toBe(7200);
    expect(wingCareEvents(w).map((x) => x.kind)).toEqual(['Fall', 'Resolved']);
  });

  it('finds the apartment of the most urgent open episode', () => {
    expect(mostUrgentAt(e, 0.25)).toBeNull();
    expect(mostUrgentAt(e, 0.75)?.apartmentId).toBe('apt-1');
    expect(mostUrgentAt(e, 1.5)).toBeNull();
  });

  it('summarises detection: count, median latency, false alerts', () => {
    const one = {
      detection: [
        { kind: 'Fall', trueT: 1, detectedT: 1.5, timeToDetectS: 0.5 },
        { kind: 'BedExit', trueT: 2, detectedT: 2.7, timeToDetectS: 0.7 },
        { kind: 'SittingOnBedEdge', trueT: 3, detectedT: null, timeToDetectS: null },
      ],
      falseAlerts: 1,
    } as never;
    expect(detectionSummary(one)).toEqual({
      detected: 2,
      total: 3,
      medianLatencyS: 0.6,
      falseAlerts: 1,
      early: [],
    });
    // The whole home: one median over every apartment's events, not a median of medians.
    const two = {
      detection: [{ kind: 'BedExit', trueT: 5, detectedT: 7, timeToDetectS: 2 }],
      falseAlerts: 2,
    } as never;
    const home = { ...w, summaries: [one, two] } as WingRecording;
    expect(homeDetection(home)).toEqual({
      detected: 3,
      total: 4,
      medianLatencyS: 0.7,
      falseAlerts: 3,
      early: [],
    });
    // N-61: a long bathroom stay raised early inside the stay is detected and listed as early
    // (apartment 4 of phase C's showcase night: 7.9 s before its reference).
    const early = {
      detection: [
        {
          kind: 'LongBathroomStay',
          trueT: 733.9,
          detectedT: 726,
          timeToDetectS: -7.9,
          earlyByS: 7.9,
        },
      ],
      falseAlerts: 0,
    } as never;
    expect(detectionSummary(early)).toEqual({
      detected: 1,
      total: 1,
      medianLatencyS: -7.9,
      falseAlerts: 0,
      early: [{ kind: 'LongBathroomStay', byS: 7.9 }],
    });
  });

  it('flags ground truth used as scaffolding', () => {
    expect(postureSourceKind('ground-truth scaffold (NOT perception)')).toBe('scaffold');
    expect(postureSourceKind('camera perception (vigil-perception INT8)')).toBe('camera');
  });

  it('bounds polygons', () => {
    expect(
      boundsOf([
        [
          [0, 1],
          [2, 3],
        ],
        [[-1, 5]],
      ]),
    ).toEqual({ min: [-1, 1], max: [2, 5] });
  });
});

describe('the wing night written by vigil-wing', () => {
  const wing: WingRecording = parseWing(wingNight);

  it('has eight apartments, each with rooms on the floor plan and a summary', () => {
    expect(wing.apartments).toHaveLength(8);
    const polys = apartmentPolygons(wing);
    for (const apt of wing.apartments) {
      expect(polys.get(apt.id)?.length ?? 0).toBeGreaterThan(0);
      expect(wing.summaries.some((s) => s.apartmentId === apt.id)).toBe(true);
    }
  });

  it('plays the fall in apartment 1 as the most urgent alarm while it is open', () => {
    const e = homeEpisodes(wing);
    const fall = wingCareEvents(wing).find((x) => x.kind === 'Fall');
    expect(fall).toBeDefined();
    const t = (fall as CareEvent).t + 1;
    const urgent = mostUrgentAt(e, t);
    expect(urgent?.residentId).toBe((fall as CareEvent).residentId);
    expect(urgent && headlineAt(urgent, t)?.kind).toBe('Fall');
  });

  it("scores the home's room nodes over every apartment's summary", () => {
    const home = homeDetection(wing);
    const each = wing.summaries.map(detectionSummary);
    expect(home.total).toBe(each.reduce((n, d) => n + d.total, 0));
    expect(home.detected).toBe(each.reduce((n, d) => n + d.detected, 0));
    expect(home.falseAlerts).toBe(each.reduce((n, d) => n + d.falseAlerts, 0));
  });
});
