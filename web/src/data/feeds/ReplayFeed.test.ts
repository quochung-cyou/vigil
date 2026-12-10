import { describe, expect, it, vi } from 'vitest';
import {
  CONTRACT_VERSION,
  type Recording,
  type RobotState,
  type WorldFrame,
} from '@/data/contract';
import { loadSummary, useLoadProgress } from '@/data/load/loadProgress';
import { loadRecording } from './loadRecording';
import { recordingCache, recordingKey } from './recordingCache';
import { ReplayFeed } from './ReplayFeed';

const robot: RobotState = {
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

function frame(t: number, x: number): WorldFrame {
  return { t, people: [], robot: { ...robot, position: [x, 0] }, objects: [], roomLight: 0 };
}

function recording(): Recording {
  return {
    meta: {
      contractVersion: CONTRACT_VERSION,
      id: 'night',
      title: 'Night',
      description: '',
      startClockS: 0,
      durationS: 2,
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
    robot: {
      name: 'robot',
      baseDiameterM: 0.46,
      baseHeightM: 0.34,
      neckMinM: 0,
      neckMaxM: 0.7,
      headDiameterM: 0.18,
      headHeightM: 0.18,
      wheelDiameterM: 0.16,
      maxSpeedRoomMS: 0.6,
      maxSpeedCorridorMS: 1,
      massKg: 22,
      compute: [],
    },
    devices: [],
    sensors: [],
    frames: [frame(0.5, 0), frame(1.5, 1), frame(2, 2)],
    events: [],
    breathing: [],
  };
}

describe('ReplayFeed', () => {
  it('starts idle and has nothing to show', () => {
    const feed = new ReplayFeed({ source: () => Promise.resolve(recording()) });
    expect(feed.status).toBe('idle');
    expect(feed.frameAt(1)).toBeNull();
    expect(feed.world).toBeNull();
    expect(feed.events).toEqual([]);
  });

  it('loads once, notifies subscribers and exposes the static world', async () => {
    const source = vi.fn(() => Promise.resolve(recording()));
    const feed = new ReplayFeed({ source });
    const statuses: string[] = [];
    feed.subscribe(() => statuses.push(feed.status));
    await Promise.all([feed.load(), feed.load()]);
    expect(source).toHaveBeenCalledTimes(1);
    expect(statuses).toEqual(['loading', 'ready']);
    expect(feed.world?.robot.baseDiameterM).toBe(0.46);
    expect(feed.meta?.id).toBe('night');
  });

  it('uses the frame times as its range and interpolates between them', async () => {
    const feed = new ReplayFeed({ source: () => Promise.resolve(recording()) });
    await feed.load();
    expect(feed.timeRange).toEqual({ start: 0.5, end: 2 });
    expect(feed.frameAt(1)?.robot.position[0]).toBeCloseTo(0.5);
    expect(feed.frameAt(1)).toBe(feed.frameAt(1));
  });

  it('reports a failed load as status error', async () => {
    const feed = new ReplayFeed({ source: () => Promise.reject(new Error('disk on fire')) });
    await expect(feed.load()).rejects.toThrow('disk on fire');
    expect(feed.status).toBe('error');
    expect(feed.error?.message).toBe('disk on fire');
  });

  it('resolves a pin when it loads: an unknown file is never fetched, another one is refused', async () => {
    const text = JSON.stringify(recording());
    const fetchImpl = vi.fn(() => Promise.resolve(new Response(text, { status: 200 })));
    const unlisted = new ReplayFeed({
      source: 'recordings/x.json',
      fetchImpl,
      expectedSha256: () => Promise.reject(new Error('x.json is not in recordings/manifest.json')),
    });
    await expect(unlisted.load()).rejects.toThrow(/not in recordings\/manifest.json/);
    expect(unlisted.status).toBe('error');
    expect(fetchImpl).not.toHaveBeenCalled();

    const { sha256Hex } = await import('./sha256');
    const listed = new ReplayFeed({
      source: 'recordings/x.json',
      fetchImpl,
      expectedSha256: () => sha256Hex(text),
    });
    await listed.load();
    expect(listed.status).toBe('ready');

    const other = new ReplayFeed({
      source: 'recordings/x.json',
      fetchImpl,
      expectedSha256: () => Promise.resolve('f'.repeat(64)),
    });
    await expect(other.load()).rejects.toThrow(/not the expected file/);
  });

  it('validates recordings from a function source too', async () => {
    const bad = { ...recording(), frames: [] };
    const feed = new ReplayFeed({ source: () => Promise.resolve(bad) });
    await expect(feed.load()).rejects.toThrow(/no frames/);
  });

  it('shows a link prefetch’s bytes when the view opens mid-load, and keeps advancing', async () => {
    const url = '/recordings/prefetch-join.json';
    const progress = { key: `apartment-recording:${url}`, label: "The apartment's night" };
    const text = new TextEncoder().encode(JSON.stringify(recording()));
    const half = Math.floor(text.length / 2);
    let push: (chunk: Uint8Array | null) => void = () => {};
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        push = (chunk) => (chunk ? controller.enqueue(chunk) : controller.close());
      },
    });
    const fetchMock = vi.fn(() =>
      Promise.resolve(new Response(body, { headers: { 'content-length': String(text.length) } })),
    );
    vi.stubGlobal('fetch', fetchMock);
    const tick = () => new Promise((r) => setTimeout(r, 60));
    try {
      // The link's prefetch (prefetchApartment): counted in the background.
      void recordingCache.get(recordingKey(url), () =>
        loadRecording(url, undefined, undefined, undefined, { ...progress, background: true }),
      );
      push(text.slice(0, half));
      await tick();
      expect(loadSummary(useLoadProgress.getState().items).count).toBe(0);
      // The view opens while it is in flight: it joins the load and shows what has arrived.
      const feed = new ReplayFeed({ source: url, progress });
      const loading = feed.load();
      await tick();
      expect(loadSummary(useLoadProgress.getState().items)).toMatchObject({
        count: 1,
        loaded: half,
        total: text.length,
        label: "The apartment's night",
      });
      push(text.slice(half));
      push(null);
      await loading;
      expect(feed.status).toBe('ready');
      expect(fetchMock).toHaveBeenCalledTimes(1);
      // Done: nothing left in the loaders.
      expect(loadSummary(useLoadProgress.getState().items).count).toBe(0);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('stops notifying after dispose', async () => {
    let resolve: (r: Recording) => void = () => undefined;
    const feed = new ReplayFeed({ source: () => new Promise<Recording>((r) => (resolve = r)) });
    const listener = vi.fn();
    feed.subscribe(listener);
    const loading = feed.load();
    listener.mockClear();
    feed.dispose();
    resolve(recording());
    await loading;
    expect(listener).not.toHaveBeenCalled();
    expect(feed.status).toBe('closed');
  });
});
