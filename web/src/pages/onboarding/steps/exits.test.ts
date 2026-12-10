import { describe, expect, it } from 'vitest';
import type { ApartmentExits, CommissioningView, ExitZoneView } from '@/data/contract';
import { draftsOf, exitsConfirmed, exitsOf, exitsValue } from './exits';

const zone = (zoneId: string, label: string): ExitZoneView => ({
  zoneId,
  label,
  polygon: [
    [0, 0],
    [0.9, 0],
    [0.9, 0.5],
  ],
  origin: 'Proposed',
  window: null,
  watch: 'Unwatched',
});

const ex: ApartmentExits = {
  apartmentId: 'apt-1',
  mapId: 'map-1',
  version: 2,
  status: 'Missing',
  zones: [zone('z1', 'Entrance'), zone('z2', 'Patio door'), zone('z3', 'Garden window')],
  windows: [],
  windowsKnown: false,
};

describe('the exits checked on site', () => {
  it('makes every exit zone that watches no window a door', () => {
    const v = exitsValue(
      ex,
      [
        { name: ' Garden window ', measure: 'NoSecureMeasure', zoneId: 'z3' },
        { name: 'Street window', measure: 'Grilles', zoneId: 'z1' },
      ],
      false,
      ' A. Berg ',
    );
    if (typeof v === 'string') throw new Error(v);
    expect([v.mapId, v.version, v.confirmedBy, v.noGroundFloorBedroomWindows]).toEqual([
      'map-1',
      2,
      'A. Berg',
      false,
    ]);
    expect(v.doors.map((d) => d.zoneId)).toEqual(['z1', 'z2']);
    // A window with a secure measure needs no zone, and names none.
    expect(v.windows).toEqual([
      { name: 'Garden window', secureMeasure: 'NoSecureMeasure', exitZoneId: 'z3' },
      { name: 'Street window', secureMeasure: 'Grilles', exitZoneId: null },
    ]);
    const none = exitsValue(ex, [], true, 'A. Berg');
    expect(typeof none === 'string' ? none : none.doors.length).toBe(3);
  });

  it('assumes nothing: every window is named and secured or watched, and someone checked', () => {
    expect(exitsValue(ex, [], false, 'A')).toMatch(/List each ground-floor bedroom window/);
    expect(exitsValue(ex, [{ name: 'W', measure: 'Railings', zoneId: null }], true, 'A')).toMatch(
      /Windows are listed/,
    );
    expect(exitsValue(ex, [{ name: 'W', measure: null, zoneId: null }], false, 'A')).toMatch(
      /Say what secures/,
    );
    expect(
      exitsValue(ex, [{ name: 'W', measure: 'NoSecureMeasure', zoneId: null }], false, 'A'),
    ).toMatch(/pick the exit zone/);
    expect(exitsValue(ex, [{ name: ' ', measure: 'Grilles', zoneId: null }], false, 'A')).toMatch(
      /Name each window/,
    );
    expect(exitsValue(ex, [], true, ' ')).toMatch(/who checked/);
    const one = { ...ex, zones: [zone('z1', 'Entrance')] };
    expect(
      exitsValue(one, [{ name: 'W', measure: 'NoSecureMeasure', zoneId: 'z1' }], false, 'A'),
    ).toMatch(/No door out is left/);
    expect(exitsValue({ ...ex, mapId: null, version: null }, [], true, 'A')).toMatch(
      /Confirm the apartment’s map first/,
    );
  });

  it('reads the record, and a snapshot from before it as not confirmed', () => {
    const comm: CommissioningView = {
      siteId: 's',
      catalogue: [],
      items: [],
      blockers: [],
      exits: [{ ...ex, status: 'SignedOff' }],
      stepDowns: [],
    };
    expect(exitsOf(comm, 'apt-1')?.status).toBe('SignedOff');
    expect(exitsConfirmed(comm, 'apt-1')).toBe(true);
    expect(exitsConfirmed({ ...comm, exits: [ex] }, 'apt-1')).toBe(false);
    const old = {
      siteId: 's',
      catalogue: [],
      items: [],
      blockers: [],
    } as unknown as CommissioningView;
    expect(exitsOf(old, 'apt-1')).toBeNull();
    expect(exitsConfirmed(null, 'apt-1')).toBe(false);
    expect(
      draftsOf({
        ...ex,
        windows: [{ name: 'W', secureMeasure: 'Grilles', exitZoneId: null, watch: 'Unwatched' }],
      }),
    ).toEqual([{ name: 'W', measure: 'Grilles', zoneId: null }]);
  });
});
