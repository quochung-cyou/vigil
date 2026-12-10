import { describe, expect, it } from 'vitest';
import { loadJsonRecording } from './loadRecording';
import { RecordingError } from './recordingErrors';
import { sha256Hex } from './sha256';

const text = JSON.stringify({ hello: 'day' });
const fetchText = (body: string) => () =>
  Promise.resolve(
    new Response(body, { status: 200, headers: { 'content-type': 'application/json' } }),
  );

describe('a recording checked by sha256', () => {
  it('hashes text as the generators do', async () => {
    expect(await sha256Hex('abc')).toBe(
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    );
  });

  it('accepts the expected file', async () => {
    const sha = await sha256Hex(text);
    const data = await loadJsonRecording('day.json', (d) => d, fetchText(text), undefined, sha);
    expect(data).toEqual({ hello: 'day' });
  });

  it('refuses any other file', async () => {
    const sha = await sha256Hex(text);
    const other = JSON.stringify({ hello: 'another run' });
    await expect(
      loadJsonRecording('day.json', (d) => d, fetchText(other), undefined, sha),
    ).rejects.toBeInstanceOf(RecordingError);
  });

  it('is not checked without an expected hash', async () => {
    const data = await loadJsonRecording('day.json', (d) => d, fetchText(text));
    expect(data).toEqual({ hello: 'day' });
  });
});
