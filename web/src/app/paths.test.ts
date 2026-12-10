import { describe, expect, it } from 'vitest';
import type { WingRecording } from '@/data/contract';
import { jsonAsset } from '@/test/fixtures';
import wingUrl from '../../public/recordings/wing_night.json.gz?inline';
import { apartmentNamed, lensFrom, residentPath } from './paths';

const wing = await jsonAsset<WingRecording>(wingUrl);

describe('apartmentNamed', () => {
  it('reads an old Twin link by apartment id or number, the first when none is named', () => {
    const third = wing.apartments[2]!;
    expect(apartmentNamed(wing, third.id)).toBe(third.id);
    expect(apartmentNamed(wing, String(third.number))).toBe(third.id);
    expect(apartmentNamed(wing, null)).toBe(wing.apartments[0]!.id);
    expect(apartmentNamed(wing, 'apt-99')).toBeUndefined();
  });
});

describe('residentPath', () => {
  it('links a resident, optionally at a time and in the family lens', () => {
    expect(residentPath('resident-3')).toBe('/resident/resident-3');
    expect(residentPath('resident-3', { t: 1234.56 })).toBe('/resident/resident-3?t=1234.6');
    expect(residentPath('resident-3', { t: 0, lens: 'family' })).toBe(
      '/resident/resident-3?t=0.0&lens=family',
    );
    // The staff lens is the default and is not written.
    expect(residentPath('resident-3', { lens: 'staff' })).toBe('/resident/resident-3');
  });

  it('carries an old link’s other deep-link parameters over', () => {
    const old = new URLSearchParams('t=137&paused=1&view=camera&hide=zones');
    expect(residentPath('resident-1', { keep: old, lens: 'family' })).toBe(
      '/resident/resident-1?t=137&paused=1&view=camera&hide=zones&lens=family',
    );
  });

  it('keeps a link’s own lens and time (the Demo apartment’s redirect to the resident view)', () => {
    const link = new URLSearchParams('lens=family&t=120.0&still=1');
    expect(residentPath('resident-1', { keep: link })).toBe(
      '/resident/resident-1?lens=family&t=120.0&still=1',
    );
  });

  it('never writes a time that is not a number, and escapes the id', () => {
    expect(residentPath('a b', { t: Number.NaN })).toBe('/resident/a%20b');
  });

  it('reads the lens back, staff unless family', () => {
    expect(lensFrom('family')).toBe('family');
    expect(lensFrom(null)).toBe('staff');
    expect(lensFrom('anything')).toBe('staff');
  });
});
