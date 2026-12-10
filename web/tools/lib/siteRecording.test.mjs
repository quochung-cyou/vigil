import { describe, expect, it } from 'vitest';
import { DEFAULT_RECORDING } from '../../src/data/config.ts';
import { readSiteRecording, SITE_RECORDING } from './siteRecording.mjs';

describe('the site recording, for the tools', () => {
  it('is the recording the site plays', () => {
    expect(SITE_RECORDING).toBe(DEFAULT_RECORDING);
  });

  it('reads the shipped copy with its meta and events', async () => {
    const recording = await readSiteRecording();
    expect(recording.meta.id).toEqual(expect.any(String));
    expect(recording.events.length).toBeGreaterThan(0);
  });
});
