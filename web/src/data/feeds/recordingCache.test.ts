import { describe, expect, it } from 'vitest';
import { createRecordingCache, recordingKey } from './recordingCache';

describe('recordingCache', () => {
  it('loads a key once and shares it, concurrent or later', async () => {
    const cache = createRecordingCache(4);
    let loads = 0;
    const load = () => {
      loads += 1;
      return Promise.resolve({ frames: [1, 2] });
    };
    const [a, b] = await Promise.all([cache.get('x', load), cache.get('x', load)]);
    expect(a).toBe(b);
    expect(await cache.get('x', load)).toBe(a);
    expect(loads).toBe(1);
  });

  it('forgets a failed load, so the next one retries', async () => {
    const cache = createRecordingCache(4);
    await expect(cache.get('x', () => Promise.reject(new Error('offline')))).rejects.toThrow();
    expect(cache.has('x')).toBe(false);
    expect(await cache.get('x', () => Promise.resolve(7))).toBe(7);
  });

  it('keeps the most recently used entries', async () => {
    const cache = createRecordingCache(2);
    await cache.get('a', () => Promise.resolve(1));
    await cache.get('b', () => Promise.resolve(2));
    await cache.get('a', () => Promise.resolve(1));
    await cache.get('c', () => Promise.resolve(3));
    expect(cache.has('a')).toBe(true);
    expect(cache.has('b')).toBe(false);
    expect(cache.has('c')).toBe(true);
  });

  it('hands out a recording every reader shares, deep-frozen in dev: a write throws', async () => {
    expect(import.meta.env.DEV).toBe(true);
    const cache = createRecordingCache(4);
    const load = () =>
      Promise.resolve({ meta: { durationS: 60 }, frames: [{ t: 0, people: [{ id: 'r1' }] }] });
    const recording = await cache.get('x', load);
    expect(() => {
      recording.meta.durationS = 1;
    }).toThrow(TypeError);
    expect(() => recording.frames.push({ t: 1, people: [] })).toThrow(TypeError);
    expect(() => recording.frames[0]?.people.splice(0, 1)).toThrow(TypeError);
    // The next reader sees the copy as it was loaded.
    const again = await cache.get('x', load);
    expect(again).toBe(recording);
    expect(again.meta.durationS).toBe(60);
    expect(again.frames[0]?.people).toHaveLength(1);
  });

  it('keys a recording by URL and the sha256 it must have', () => {
    expect(recordingKey('/r/a.json.gz')).toBe('/r/a.json.gz');
    expect(recordingKey('/r/a.json.gz', 'ab')).not.toBe(recordingKey('/r/a.json.gz', 'cd'));
  });
});
