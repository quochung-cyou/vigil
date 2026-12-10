import { describe, expect, it } from 'vitest';
import type {
  ApartmentView,
  CategorySpec,
  CommissioningItemView,
  CommissioningView,
  DeviceView,
  MemberView,
  SiteView,
} from '@/data/contract';
import { groupBlockers, offered, WHERE } from './goLive';
import { nextLabels } from './homeLabels';
import { firstOpenStep, onboardingSteps } from './progress';

const SITE = 'site-1';

function device(kind: DeviceView['kind'], seen: boolean, apartmentId: string | null): DeviceView {
  return {
    id: `${kind}-${apartmentId ?? 'home'}`,
    serial: `${kind.toUpperCase()}-1`,
    kind,
    model: 'm',
    firmware: null,
    state: seen ? 'Active' : 'Claimed',
    siteId: SITE,
    apartmentId,
    claimedAt: '2026-11-12T10:00:00Z',
    lastSeenAt: seen ? '2026-11-12T10:01:00Z' : null,
    online: seen,
  };
}

function apartment(id: string, over: Partial<ApartmentView> = {}): ApartmentView {
  return {
    id,
    siteId: SITE,
    unitId: 'u1',
    label: id,
    siteModelId: null,
    status: 'Setup',
    resident: null,
    devices: [],
    map: null,
    draftMap: null,
    lastState: null,
    robot: null,
    openAlarm: null,
    blockers: [],
    ...over,
  };
}

function site(apartments: ApartmentView[]): SiteView {
  return {
    id: SITE,
    name: 'Rosewood',
    timezone: 'Europe/Copenhagen',
    address: null,
    counts: {
      sites: 1,
      apartments: apartments.length,
      apartmentsLive: 0,
      residents: 0,
      devices: 0,
      devicesOnline: 0,
      openAlarms: 0,
    },
    units: [{ id: 'u1', name: 'East wing', apartments }],
  };
}

const NO_COMM: CommissioningView = {
  siteId: SITE,
  catalogue: [],
  items: [],
  blockers: [],
  exits: [],
  stepDowns: [],
};

describe('onboarding progress, from what the cloud records', () => {
  it('starts at the home when there is none', () => {
    const steps = onboardingSteps({ site: null, devices: [], members: [], commissioning: null });
    expect(firstOpenStep(steps)).toBe('home');
    expect(steps.every((s) => !s.done)).toBe(true);
  });

  it('moves on to the devices once the home has apartments, and on once each has been heard from', () => {
    const a = apartment('Room 1');
    let steps = onboardingSteps({
      site: site([a]),
      devices: [],
      members: [],
      commissioning: NO_COMM,
    });
    expect(steps[0]?.done).toBe(true);
    expect(firstOpenStep(steps)).toBe('devices');

    // Paired but never heard from: still the devices step.
    const paired = apartment('Room 1', {
      devices: [device('Robot', false, 'Room 1'), device('RoomNode', false, 'Room 1')],
    });
    steps = onboardingSteps({
      site: site([paired]),
      devices: [device('Gateway', true, null)],
      members: [],
      commissioning: NO_COMM,
    });
    expect(firstOpenStep(steps)).toBe('devices');

    const heard = apartment('Room 1', {
      devices: [device('Robot', true, 'Room 1'), device('RoomNode', true, 'Room 1')],
    });
    steps = onboardingSteps({
      site: site([heard]),
      devices: [device('Gateway', true, null)],
      members: [],
      commissioning: NO_COMM,
    });
    expect(firstOpenStep(steps)).toBe('map');
    expect(steps[1]?.summary).toBe('Gateway online · 1 of 1 apartments connected');
  });

  it('counts a resident’s care plan only once both items are entered', () => {
    const resident = {
      id: 'r1',
      pseudonym: 'P-1',
      label: 'Ann',
      apartmentId: 'Room 1',
      usesWalkingAid: true,
      fallRisk: 'High' as const,
      admittedAt: '2026-11-12T10:00:00Z',
    };
    const a = apartment('Room 1', { resident });
    const item = (category: CommissioningItemView['category']): CommissioningItemView => ({
      id: category,
      category,
      scopeId: 'r1',
      status: 'Collected',
      source: 'account:x',
      valueSha256: '',
      value: '{}',
      collectedAt: '',
      signedOffBy: null,
      signedOffAt: null,
    });
    const half = { ...NO_COMM, items: [item('AlarmThresholds')] };
    const full = { ...NO_COMM, items: [item('AlarmThresholds'), item('Consent')] };
    const at = (c: CommissioningView) =>
      onboardingSteps({ site: site([a]), devices: [], members: [], commissioning: c })[4];
    expect(at(half)?.done).toBe(false);
    expect(at(full)?.done).toBe(true);
  });

  it('checks a map only once its ways out are checked on site and signed off', () => {
    const map = {
      id: 'm1',
      apartmentId: 'Room 1',
      version: 1,
      status: 'Confirmed' as const,
      source: 'FloorPlanImport' as const,
      format: 'vigil-layout/1',
      sha256: '',
      bytes: 0,
      uploadedBy: 'Admin',
      createdAt: '',
      confirmedAt: '',
      zones: [],
      sensors: [],
    };
    const a = apartment('Room 1', { map });
    type Status = 'Missing' | 'Collected' | 'SignedOff';
    const exits = (status: Status, steps: Status = 'SignedOff'): CommissioningView => ({
      ...NO_COMM,
      exits: [
        {
          apartmentId: 'Room 1',
          mapId: 'm1',
          version: 1,
          status,
          zones: [],
          windows: [],
          windowsKnown: status !== 'Missing',
        },
      ],
      stepDowns: [
        {
          apartmentId: 'Room 1',
          mapId: 'm1',
          version: 1,
          status: steps,
          rooms: [],
          thresholdsRemoved: steps !== 'Missing',
        },
      ],
    });
    const review = (c: CommissioningView | null) =>
      onboardingSteps({ site: site([a]), devices: [], members: [], commissioning: c })[3];
    expect(review(exits('Missing'))?.done).toBe(false);
    expect(review(exits('Collected'))?.done).toBe(false);
    expect(review(exits('SignedOff'))?.done).toBe(true);
    expect(review(exits('SignedOff'))?.summary).toBe(
      '1 of 1 maps checked · 1 of 1 with every way out checked · 1 of 1 free of step-downs',
    );
    // The rooms' step-downs too (ledger N-31): not done until signed off.
    expect(review(exits('SignedOff', 'Missing'))?.done).toBe(false);
    expect(review(exits('SignedOff', 'Collected'))?.done).toBe(false);
    // A snapshot from before the exits were recorded has none: not checked.
    const old = {
      siteId: SITE,
      catalogue: [],
      items: [],
      blockers: [],
    } as unknown as CommissioningView;
    expect(review(old)?.done).toBe(false);
  });

  it('counts care staff, not the manager or family', () => {
    const m = (role: MemberView['role']): MemberView => ({
      accountId: role,
      email: `${role}@x`,
      displayName: role,
      role,
      residentId: null,
    });
    const s = site([apartment('Room 1')]);
    expect(
      onboardingSteps({
        site: s,
        devices: [],
        members: [m('Admin'), m('Family')],
        commissioning: NO_COMM,
      })[5]?.done,
    ).toBe(false);
    expect(
      onboardingSteps({
        site: s,
        devices: [],
        members: [m('Admin'), m('Nurse')],
        commissioning: NO_COMM,
      })[5]?.done,
    ).toBe(true);
  });
});

describe('go-live blockers', () => {
  it('names every commissioning category in use and groups them in the wizard’s order', () => {
    // 34 categories, one retired (the walking aid hitch).
    expect(Object.keys(WHERE)).toHaveLength(33);
    expect(Object.keys(WHERE)).not.toContain('WalkerHitch');
    const g = groupBlockers(['Consent', 'FloorReflectance', 'Zones', 'DeviceIds']);
    expect(g.map((x) => x.where)).toEqual(['devices', 'review', 'residents', 'installer']);
  });

  it('never shows the retired walker hitch, as a blocker or as something to record', () => {
    // A Demo snapshot exported before the retirement still lists it as missing.
    const g = groupBlockers(['WalkerHitch', 'Consent']);
    expect(g).toEqual([{ where: 'residents', items: ['Consent'] }]);
    expect(groupBlockers(['WalkerHitch'])).toEqual([]);
    const spec = (category: CategorySpec['category'], retired?: boolean): CategorySpec => ({
      category,
      title: category,
      scope: 'Resident',
      collectedBy: 'Configuration',
      requiredForLive: false,
      signOff: 'Admin',
      demoHardCodes: '',
      retired: retired ?? false,
    });
    // Retired by the cloud's flag, and by name in a catalogue from before the flag.
    const old = { ...spec('WalkerHitch'), retired: undefined } as unknown as CategorySpec;
    expect(
      offered([spec('Consent'), spec('WalkerHitch', true), old, spec('Zones', true)]).map(
        (s) => s.category,
      ),
    ).toEqual(['Consent']);
  });
});

describe('apartment names', () => {
  it('continue the home’s numbering', () => {
    expect(nextLabels([], 'Room', 3)).toEqual(['Room 1', 'Room 2', 'Room 3']);
    expect(nextLabels(['Room 1', 'Room 7', 'Suite 2'], 'Room', 2)).toEqual(['Room 8', 'Room 9']);
    expect(nextLabels(['Suite 2'], 'Suite', 1)).toEqual(['Suite 3']);
  });
});
