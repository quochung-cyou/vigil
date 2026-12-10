import { describe, expect, it } from 'vitest';
import { createRecordingCache } from '@/data/feeds/recordingCache';
import { perceptionFile } from './stores';

const URL_ = '/recordings/wing_night_apt-3_perception.json.gz';

/** A fetch that answers with `status`, counting its calls. */
function fetchAnswering(status: () => number) {
  const calls = { n: 0 };
  const fetchImpl = (): Promise<Response> => {
    calls.n += 1;
    const s = status();
    // The body is never read for a 404; any other status here is an error the store reports.
    return Promise.resolve(new Response(s === 404 ? 'not found' : '{}', { status: s }));
  };
  return { calls, fetchImpl };
}

describe('perceptionFile', () => {
  it('keys the cache by the manifest sha256, so a data update reads the new file', async () => {
    // The keys the cache is asked for, as the night's recording is keyed (URL and sha256).
    const real = createRecordingCache(4);
    const keys: string[] = [];
    const cache = {
      ...real,
      get: <T>(key: string, load: () => Promise<T>) => {
        keys.push(key);
        return real.get(key, load);
      },
    };
    const { fetchImpl } = fetchAnswering(() => 404);
    let sha = 'a'.repeat(64);
    await perceptionFile(URL_, { fetchImpl, sha256Of: () => Promise.resolve(sha), cache });
    sha = 'b'.repeat(64);
    await perceptionFile(URL_, { fetchImpl, sha256Of: () => Promise.resolve(sha), cache });
    expect(keys).toEqual([`${URL_}#sha256=${'a'.repeat(64)}`, `${URL_}#sha256=${'b'.repeat(64)}`]);
  });

  it('does not remember absence: a 404 during a deploy is asked again next time', async () => {
    const cache = createRecordingCache(4);
    const sha = () => Promise.resolve('c'.repeat(64));
    let status = 404;
    const { calls, fetchImpl } = fetchAnswering(() => status);
    expect(await perceptionFile(URL_, { fetchImpl, sha256Of: sha, cache })).toBeNull();
    expect(cache.has(`${URL_}#sha256=${'c'.repeat(64)}`)).toBe(false);
    status = 500;
    await expect(perceptionFile(URL_, { fetchImpl, sha256Of: sha, cache })).rejects.toThrow(
      /HTTP 500/,
    );
    expect(calls.n).toBe(2);
  });

  it('reads a file the manifest does not list each time, never from the cache', async () => {
    const cache = createRecordingCache(4);
    const { calls, fetchImpl } = fetchAnswering(() => 404);
    await perceptionFile(URL_, { fetchImpl, sha256Of: () => Promise.resolve(null), cache });
    await perceptionFile(URL_, { fetchImpl, sha256Of: () => Promise.resolve(null), cache });
    expect(calls.n).toBe(2);
    expect(cache.has(URL_)).toBe(false);
  });
});
