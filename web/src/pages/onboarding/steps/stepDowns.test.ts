import { describe, expect, it } from 'vitest';
import type { ApartmentStepDowns, CommissioningView } from '@/data/contract';
import { stepDownsConfirmed, stepDownsOf, stepDownsValue } from './stepDowns';

const sd: ApartmentStepDowns = {
  apartmentId: 'apt-1',
  mapId: 'map-1',
  version: 2,
  status: 'Missing',
  rooms: [
    { roomId: 'r-bed', label: 'Bedroom', watch: 'Unwatched' },
    { roomId: 'r-bath', label: 'Bathroom', watch: 'Unwatched' },
  ],
  thresholdsRemoved: false,
};

describe('the rooms checked for step-downs', () => {
  it('sends every room only once each is ticked, with the thresholds removed', () => {
    const v = stepDownsValue(sd, new Set(['r-bath', 'r-bed']), true, ' A. Berg ');
    expect(v).toEqual({
      mapId: 'map-1',
      version: 2,
      rooms: [
        { roomId: 'r-bed', noStepDown: true },
        { roomId: 'r-bath', noStepDown: true },
      ],
      thresholdsRemoved: true,
      checkedBy: 'A. Berg',
    });
  });

  it('ticks nothing by default and says why a room with a step-down stops going live', () => {
    const none = stepDownsValue(sd, new Set(), true, 'A');
    expect(none).toMatch(/Bedroom, Bathroom/);
    expect(none).toMatch(/cannot go live in an apartment with a step-down in a room it drives\.$/);
    expect(none).not.toMatch(/ledger|\bN-\d{2}\b/);
    expect(stepDownsValue(sd, new Set(['r-bed']), true, 'A')).toMatch(/: Bathroom\./);
    expect(stepDownsValue(sd, new Set(['r-bed', 'r-bath']), false, 'A')).toMatch(/threshold/);
    expect(stepDownsValue(sd, new Set(['r-bed', 'r-bath']), true, ' ')).toMatch(/who checked/);
    expect(stepDownsValue({ ...sd, mapId: null, version: null }, new Set(), true, 'A')).toMatch(
      /Confirm the apartment’s map first/,
    );
  });

  it('reads the record, and a snapshot from before it as not confirmed', () => {
    const comm: CommissioningView = {
      siteId: 's',
      catalogue: [],
      items: [],
      blockers: [],
      exits: [],
      stepDowns: [{ ...sd, status: 'SignedOff' }],
    };
    expect(stepDownsConfirmed(comm, 'apt-1')).toBe(true);
    expect(stepDownsConfirmed({ ...comm, stepDowns: [sd] }, 'apt-1')).toBe(false);
    const old = {
      siteId: 's',
      catalogue: [],
      items: [],
      blockers: [],
    } as unknown as CommissioningView;
    expect(stepDownsOf(old, 'apt-1')).toBeNull();
    expect(stepDownsConfirmed(null, 'apt-1')).toBe(false);
  });
});
