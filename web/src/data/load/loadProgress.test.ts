import { beforeEach, describe, expect, it } from 'vitest';
import { loadSummary, trackedFetch, trackParse, useLoadProgress } from './loadProgress';

function streamResponse(chunks: Uint8Array[], length: number | null): Response {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const c of chunks) controller.enqueue(c);
      controller.close();
    },
  });
  const headers = new Headers();
  if (length !== null) headers.set('content-length', String(length));
  return new Response(body, { headers });
}

describe('trackedFetch', () => {
  beforeEach(() => useLoadProgress.setState({ items: {}, wanted: {} }));

  it('streams the whole body and reports real bytes against Content-Length', async () => {
    const chunks = [new Uint8Array([1, 2, 3]), new Uint8Array([4, 5])];
    const fake = (() => Promise.resolve(streamResponse(chunks, 5))) as unknown as typeof fetch;
    const { bytes } = await trackedFetch('/x.json', 'x', 'Recording', fake);
    expect(Array.from(bytes)).toEqual([1, 2, 3, 4, 5]);
    expect(useLoadProgress.getState().items.x).toMatchObject({ loaded: 5, total: 5 });
    const parsed = await trackParse('x', () => bytes.length);
    expect(parsed).toBe(5);
    expect(useLoadProgress.getState().items.x).toBeUndefined();
  });

  it('reports bytes so far and no total when the server sends no Content-Length', async () => {
    const fake = (() =>
      Promise.resolve(streamResponse([new Uint8Array(7)], null))) as unknown as typeof fetch;
    await trackedFetch('/y.json', 'y', 'Wing', fake);
    expect(useLoadProgress.getState().items.y).toMatchObject({ loaded: 7, total: null });
    const s = loadSummary(useLoadProgress.getState().items);
    expect(s).toMatchObject({ count: 1, loaded: 7, total: null, phase: 'download' });
  });

  it('sums several downloads and names each kind once', () => {
    const s = loadSummary({
      night: { label: 'The care home night', phase: 'download', loaded: 50, total: 100 },
      a: { label: 'The people', phase: 'download', loaded: 10, total: 400 },
      b: { label: 'The people', phase: 'download', loaded: 0, total: 500 },
    });
    expect(s).toMatchObject({ count: 3, loaded: 60, total: 1000, phase: 'download' });
    expect(s.label).toBe('The care home night and the people');
  });

  it('keeps a prefetch out of the loaders until a view joins it, then shows every byte', async () => {
    let push: (chunk: Uint8Array | null) => void = () => {};
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        push = (chunk) => (chunk ? controller.enqueue(chunk) : controller.close());
      },
    });
    const headers = new Headers({ 'content-length': '500' });
    const fake = (() =>
      Promise.resolve(new Response(body, { headers }))) as unknown as typeof fetch;
    const tick = () => new Promise((r) => setTimeout(r, 60));
    const done = trackedFetch('/apt.json.gz', 'apt', "The apartment's night", fake, {
      background: true,
    });
    push(new Uint8Array(300));
    await tick();
    // Pointing at a link: the bytes are counted, but no loader shows them.
    expect(useLoadProgress.getState().items.apt).toMatchObject({ loaded: 300, background: true });
    expect(loadSummary(useLoadProgress.getState().items).count).toBe(0);
    // The view opens mid-prefetch: what has arrived shows at once.
    useLoadProgress.getState().promote('apt');
    expect(loadSummary(useLoadProgress.getState().items)).toMatchObject({
      count: 1,
      loaded: 300,
      total: 500,
    });
    // And it keeps advancing with the same load.
    push(new Uint8Array(200));
    push(null);
    await done;
    expect(loadSummary(useLoadProgress.getState().items)).toMatchObject({
      loaded: 500,
      total: 500,
    });
  });

  it('shows a prefetch at once when the view was waiting before it started', async () => {
    useLoadProgress.getState().promote('late');
    const fake = (() =>
      Promise.resolve(streamResponse([new Uint8Array(9)], 9))) as unknown as typeof fetch;
    await trackedFetch('/late.json', 'late', 'Night', fake, { background: true });
    expect(loadSummary(useLoadProgress.getState().items)).toMatchObject({ count: 1, loaded: 9 });
  });

  it('marks a failed load as an error', async () => {
    const fake = (() => Promise.reject(new Error('offline'))) as unknown as typeof fetch;
    await expect(trackedFetch('/z.json', 'z', 'Day', fake)).rejects.toThrow('offline');
    expect(useLoadProgress.getState().items.z?.phase).toBe('error');
  });
});
