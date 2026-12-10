import { describe, expect, it } from 'vitest';
import type { SiteMap } from '@/data/contract';
import { ApiError, type ApiSource } from '@/data/api/source';
import { loadMappingRun } from './mappingRun';

/** A source answering only what a test gives it (the cloud's two C2 read paths). */
function source(files: Record<string, unknown>): ApiSource {
  const missing = (path: string) => new ApiError(404, 'no_replay', `${path} not found`);
  return {
    kind: 'live',
    get: <T>(path: string) =>
      path in files ? Promise.resolve(files[path] as T) : Promise.reject(missing(path)),
    getBytes: (path: string) =>
      files[path] instanceof ArrayBuffer
        ? Promise.resolve(files[path])
        : Promise.reject(missing(path)),
    post: () => Promise.reject(new Error('read only')),
    patch: () => Promise.reject(new Error('read only')),
  };
}

const MAP = { mesh: null } as unknown as SiteMap;

describe('a robot’s run from the cloud', () => {
  it('is null while the robot has not sent it', async () => {
    await expect(loadMappingRun(source({}), '/api/v1/t/x', 'map-1', MAP)).resolves.toBeNull();
  });

  it('refuses a manifest that is not a mapping replay', async () => {
    const s = source({ '/api/v1/t/x/maps/map-1/replay': { format: 'something-else' } });
    await expect(loadMappingRun(s, '/api/v1/t/x', 'map-1', MAP)).rejects.toThrow();
  });
});
