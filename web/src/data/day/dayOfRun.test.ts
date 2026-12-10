import { describe, expect, it } from 'vitest';
import type { DayFrames, DayRecording, WingRecording } from '@/data/contract';
import { jsonAsset } from '@/test/fixtures';
import dayText from '../../../public/recordings/day.json?raw';
import wingUrl from '../../../public/recordings/wing_night.json.gz?inline';
import { dayOfRun } from './dayOfRun';
import { dayClockOf, playbackTimeOf } from './useDayClockFollowsPlayback';

const day = JSON.parse(dayText) as DayRecording;
const wing = await jsonAsset<WingRecording>(wingUrl);
const apartment = wing.apartments[0]!;

function frames(sha256: string, startClockS = -21_600): DayFrames {
  return {
    apartmentId: apartment.id,
    residentIds: [apartment.residentId],
    recordingId: `run_${apartment.id}`,
    file: `run_${apartment.id}.json.gz`,
    sha256,
    startClockS,
    sourceFrames: 10,
    keptFrames: 4,
    tolerances: [],
  };
}

describe('dayOfRun', () => {
  it('gives nothing for a day file without frames: never another run on this clock', () => {
    expect(day.frames ?? []).toHaveLength(0);
    expect(dayOfRun(day, { ...apartment, recordingSha256: 'abc' })).toBeNull();
  });

  it('matches only the exact recording the view plays', () => {
    const assembled = { ...day, frames: [frames('abc')] };
    expect(dayOfRun(assembled, { ...apartment, recordingSha256: 'abd' })).toBeNull();
    const unpinned = { ...apartment };
    delete unpinned.recordingSha256;
    expect(dayOfRun(assembled, unpinned)).toBeNull();
    const run = dayOfRun(assembled, { ...apartment, recordingSha256: 'abc' });
    expect(run?.resident.info.id).toBe(apartment.residentId);
    expect(run?.startClockS).toBe(-21_600);
  });

  it('puts playback time on the day and back', () => {
    // A run from 18:00 the evening before: t = 6 h is midnight of the day.
    expect(dayClockOf(-21_600, 21_600)).toBe(0);
    expect(dayClockOf(-21_600, 0)).toBe(-21_600);
    expect(playbackTimeOf(-21_600, 3_600)).toBe(25_200);
  });
});
