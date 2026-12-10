import { describe, expect, it } from 'vitest';
import type { WingRecording } from '@/data/contract';
import {
  apartmentOf,
  apartmentOfResident,
  apartmentRecordingId,
  apartmentRecordingPath,
  residentOfApartment,
  streamPathFor,
} from './apartments';

/** The parts of a wing recording these lookups read. */
const wing = {
  meta: { id: 'wing_night' },
  apartments: [
    { id: 'apt-3', residentId: 'resident-3' },
    { id: 'apt-8', residentId: 'resident-8' },
  ],
} as unknown as WingRecording;

describe('home file conventions (as vigil-wing/src/output.rs writes them)', () => {
  it('names an apartment recording after the run and the apartment', () => {
    expect(apartmentRecordingId('apt-3')).toBe('wing_night_apt-3');
    expect(apartmentRecordingPath('apt-3')).toBe('recordings/wing_night_apt-3.json.gz');
    expect(streamPathFor('wing_night_apt-3')).toBe('renders/stream/wing_night_apt-3/stream.json');
  });

  it('maps residents and apartments both ways from the wing', () => {
    expect(apartmentOfResident(wing, 'resident-8')?.id).toBe('apt-8');
    expect(apartmentOfResident(wing, 'resident-1')).toBeUndefined();
    expect(residentOfApartment(wing, 'apt-3')).toBe('resident-3');
    expect(residentOfApartment(wing, 'apt-9')).toBeUndefined();
  });

  it('knows which apartment of the run a recording is', () => {
    expect(apartmentOf(wing, 'wing_night_apt-8')?.id).toBe('apt-8');
    expect(apartmentOf(wing, 'night_bed_exit')).toBeUndefined();
    expect(apartmentOf(wing, 'wing_night_apt-9')).toBeUndefined();
    expect(apartmentOf(wing, 'wing_routine_n00_apt-3')).toBeUndefined();
  });
});
