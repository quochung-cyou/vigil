import { describe, expect, it } from 'vitest';
import { CONTRACT_VERSION } from '@/data/contract';
import { loadRecording, parseRecording, type FetchLike } from './loadRecording';
import { RecordingError } from './recordingErrors';

/** The smallest object that passes validation; built fresh for each test. */
function minimal(): Record<string, unknown> {
  const robot = {
    position: [0, 0],
    yawRad: 0,
    linearSpeedMS: 0,
    neckM: 0,
    headPitchRad: 0,
    mode: 'Docked',
    light: 'Off',
    path: [],
    batteryPct: 90,
    towing: null,
    shutterOpen: false,
  };
  return {
    meta: {
      contractVersion: CONTRACT_VERSION,
      id: 'test',
      title: 'Test',
      description: '',
      startClockS: 3 * 3600,
      durationS: 0.2,
      frameRateHz: 10,
      generator: 'test',
      physicsNotes: [],
    },
    layout: {
      name: 'flat',
      ceilingHeightM: 2.5,
      rooms: [],
      walls: [],
      openings: [],
      furniture: [],
      zones: [],
    },
    residents: [],
    robot: {},
    devices: [],
    sensors: [],
    frames: [0, 0.1, 0.2].map((t) => ({ t, people: [], robot, objects: [], roomLight: 0 })),
    events: [
      { t: 0.2, kind: 'Resolved' },
      { t: 0.1, kind: 'BedExit' },
    ],
    breathing: [],
  };
}

function expectError(fn: () => unknown, kind: RecordingError['kind'], text: RegExp): void {
  try {
    fn();
  } catch (error) {
    expect(error).toBeInstanceOf(RecordingError);
    expect((error as RecordingError).kind).toBe(kind);
    expect((error as RecordingError).message).toMatch(text);
    return;
  }
  throw new Error('expected an error');
}

describe('parseRecording', () => {
  it('accepts a minimal recording and sorts events by time', () => {
    const rec = parseRecording(minimal());
    expect(rec.frames).toHaveLength(3);
    expect(rec.events.map((e) => e.t)).toEqual([0.1, 0.2]);
  });

  it('rejects another contract version with an actionable message', () => {
    const data = minimal();
    (data.meta as Record<string, unknown>).contractVersion = CONTRACT_VERSION + 1;
    expectError(() => parseRecording(data), 'version', /Regenerate the recording/);
  });

  it('names the missing section', () => {
    const data = minimal();
    delete data.layout;
    expectError(() => parseRecording(data), 'invalid', /"layout"/);
    const noWalls = minimal();
    delete (noWalls.layout as Record<string, unknown>).walls;
    expectError(() => parseRecording(noWalls), 'invalid', /layout\.walls/);
  });

  it('rejects empty or unordered frames', () => {
    const empty = minimal();
    empty.frames = [];
    expectError(() => parseRecording(empty), 'invalid', /no frames/);
    const unordered = minimal();
    (unordered.frames as { t: number }[]).reverse();
    expectError(() => parseRecording(unordered), 'invalid', /time order/);
  });

  it('rejects non-objects', () => {
    expectError(() => parseRecording([]), 'invalid', /not a JSON object/);
    expectError(() => parseRecording(null), 'invalid', /not a JSON object/);
  });
});

function respond(body: string, status = 200, type = 'application/json'): FetchLike {
  return () => Promise.resolve(new Response(body, { status, headers: { 'content-type': type } }));
}

describe('loadRecording', () => {
  it('fetches and validates', async () => {
    const rec = await loadRecording('/r.json', respond(JSON.stringify(minimal())));
    expect(rec.meta.id).toBe('test');
  });

  it('reports a missing file as not-found, including an HTML fallback page', async () => {
    await expect(loadRecording('/r.json', respond('nope', 404))).rejects.toMatchObject({
      kind: 'not-found',
      url: '/r.json',
    });
    await expect(
      loadRecording('/r.json', respond('<!doctype html>', 200, 'text/html')),
    ).rejects.toMatchObject({ kind: 'not-found' });
  });

  it('reports network failures and server errors', async () => {
    const offline: FetchLike = () => Promise.reject(new Error('offline'));
    await expect(loadRecording('/r.json', offline)).rejects.toMatchObject({ kind: 'network' });
    await expect(loadRecording('/r.json', respond('x', 500))).rejects.toMatchObject({
      kind: 'network',
    });
  });

  it('reports invalid JSON and attaches the url to validation errors', async () => {
    await expect(loadRecording('/r.json', respond('{'))).rejects.toMatchObject({ kind: 'invalid' });
    await expect(loadRecording('/r.json', respond('{}'))).rejects.toMatchObject({
      kind: 'invalid',
      url: '/r.json',
    });
  });
});
