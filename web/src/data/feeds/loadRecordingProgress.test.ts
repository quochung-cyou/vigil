import { describe, expect, it } from 'vitest';
import { useLoadProgress } from '@/data/load/loadProgress';
import { loadJsonRecording } from './loadRecording';

/** A fetch answering `body` with `status`, as a static host would. */
const answer = (body: string, status = 200) => () =>
  Promise.resolve(
    new Response(body, {
      status,
      headers: { 'content-type': 'application/json', 'content-length': String(body.length) },
    }),
  );

describe('a tracked recording load (the stage loader)', () => {
  it('reports the download, then the parse, and clears when done', async () => {
    const value = await loadJsonRecording('/r.json', (d) => d as { a: number }, answer('{"a":1}'), undefined, undefined, {
      key: 'test-ok',
      label: 'A night',
    });
    expect(value).toEqual({ a: 1 });
    expect(useLoadProgress.getState().items['test-ok']).toBeUndefined();
  });

  it('shows a missing file as failed, with the same error as an untracked load', async () => {
    await expect(
      loadJsonRecording('/missing.json', (d) => d, answer('', 404), undefined, undefined, { key: 'test-404', label: 'A night' }),
    ).rejects.toMatchObject({ kind: 'not-found' });
    expect(useLoadProgress.getState().items['test-404']?.phase).toBe('error');
  });
});
