import { beforeEach, describe, expect, it } from 'vitest';
import { useLoadProgress } from './loadProgress';
import { trackLoaderProgress } from './loaderProgress';

/** A loader whose loads the test drives: progress events, then load or error. */
function fakeLoader() {
  const calls: {
    url: string;
    onLoad: (d: never) => void;
    onProgress?: (e: ProgressEvent) => void;
    onError?: (e: unknown) => void;
  }[] = [];
  return {
    calls,
    load(
      url: string,
      onLoad: (d: never) => void,
      onProgress?: (e: ProgressEvent) => void,
      onError?: (e: unknown) => void,
    ) {
      calls.push({ url, onLoad, onProgress, onError });
    },
  };
}

const progress = (loaded: number, total = 0) =>
  ({ loaded, total, lengthComputable: total > 0 }) as ProgressEvent;

describe('trackLoaderProgress', () => {
  beforeEach(() => useLoadProgress.setState({ items: {} }));

  const humans = (url: string) =>
    url.endsWith('.glb') ? { label: 'The people', bytes: 1000 } : null;

  it('reports a named file against its known size, then clears it when loaded', () => {
    const loader = fakeLoader();
    trackLoaderProgress(loader, humans);
    trackLoaderProgress(loader, humans);
    let loaded = false;
    loader.load('humans/a.glb', () => {
      loaded = true;
    });
    expect(loader.calls).toHaveLength(1);
    expect(useLoadProgress.getState().items['loader:humans/a.glb']).toMatchObject({
      label: 'The people',
      phase: 'download',
      loaded: 0,
      total: 1000,
    });
    loader.calls[0]?.onProgress?.(progress(400));
    expect(useLoadProgress.getState().items['loader:humans/a.glb']).toMatchObject({
      loaded: 400,
      total: 1000,
    });
    loader.calls[0]?.onLoad(undefined as never);
    expect(loaded).toBe(true);
    expect(useLoadProgress.getState().items['loader:humans/a.glb']).toBeUndefined();
  });

  it('prefers the server’s Content-Length, leaves other URLs alone, and marks a failure', () => {
    const loader = fakeLoader();
    trackLoaderProgress(loader, humans);
    loader.load(
      'humans/b.glb',
      () => {},
      undefined,
      () => {},
    );
    loader.calls[0]?.onProgress?.(progress(10, 2000));
    expect(useLoadProgress.getState().items['loader:humans/b.glb']?.total).toBe(2000);
    loader.calls[0]?.onError?.(new Error('404'));
    expect(useLoadProgress.getState().items['loader:humans/b.glb']?.phase).toBe('error');
    loader.load('hardware/robot.gltf', () => {});
    expect(Object.keys(useLoadProgress.getState().items)).toEqual(['loader:humans/b.glb']);
  });
});
