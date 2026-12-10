/**
 * Where a care home is in onboarding, read from what the cloud already
 * records (no progress of its own): the home and its apartments, the
 * devices and whether each has been heard from, the maps, the residents and
 * their care-plan items, the staff, and each apartment's status. So a
 * manager who leaves and comes back lands on the first step not yet done.
 */
import type {
  ApartmentView,
  CommissioningView,
  DataCategory,
  DeviceView,
  MemberView,
  SiteView,
} from '@/data/contract';
import { exitsConfirmed } from './steps/exits';
import { stepDownsConfirmed } from './steps/stepDowns';

export type StepKey = 'home' | 'devices' | 'map' | 'review' | 'residents' | 'staff' | 'live';

export interface StepDef {
  key: StepKey;
  /** The step's question or task, as the screen's heading. */
  title: string;
  /** A word or two for the progress bar. */
  short: string;
}

export const STEPS: readonly StepDef[] = [
  { key: 'home', title: 'Your care home', short: 'Home' },
  { key: 'devices', title: 'Connect the devices', short: 'Devices' },
  { key: 'map', title: 'The robot maps each apartment', short: 'Mapping' },
  { key: 'review', title: 'Check the map', short: 'Check map' },
  { key: 'residents', title: 'Residents and their care', short: 'Residents' },
  { key: 'staff', title: 'Your staff', short: 'Staff' },
  { key: 'live', title: 'Go live', short: 'Go live' },
];

export interface StepState extends StepDef {
  done: boolean;
  /** What is done so far, in a few plain words. */
  summary: string;
}

export interface ProgressInput {
  site: SiteView | null;
  /** Every device of the organisation (the gateway belongs to the home, not an apartment). */
  devices: readonly DeviceView[];
  /** The organisation's members (admins only can list them; null when not known). */
  members: readonly MemberView[] | null;
  commissioning: CommissioningView | null;
}

/** The care-plan items a resident needs before their apartment can go live (vigil-cloud commissioning.rs). */
export const CARE_PLAN_ITEMS: readonly DataCategory[] = ['AlarmThresholds', 'Consent'];

export function apartmentsOf(site: SiteView | null): ApartmentView[] {
  return site?.units.flatMap((u) => u.apartments) ?? [];
}

/** The gateway(s) of a home: its devices that belong to no apartment. */
export function gatewaysOf(site: SiteView | null, devices: readonly DeviceView[]): DeviceView[] {
  return site
    ? devices.filter((d) => d.siteId === site.id && d.kind === 'Gateway' && d.state !== 'Retired')
    : [];
}

/** An apartment's robot and room node are claimed and have been heard from. */
export function apartmentConnected(a: ApartmentView): boolean {
  const robot = a.devices.find((d) => d.kind === 'Robot');
  const node = a.devices.find((d) => d.kind === 'RoomNode');
  return Boolean(robot?.lastSeenAt && node?.lastSeenAt);
}

/** The resident's care-plan items that have been entered (awaiting sign-off or signed off). */
export function carePlanEntered(
  residentId: string,
  comm: CommissioningView | null,
): DataCategory[] {
  if (!comm) return [];
  return CARE_PLAN_ITEMS.filter((c) =>
    comm.items.some((i) => i.category === c && i.scopeId === residentId && i.status !== 'Missing'),
  );
}

function count(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

export function onboardingSteps(input: ProgressInput): StepState[] {
  const { site, devices, members, commissioning } = input;
  const apts = apartmentsOf(site);
  const n = apts.length;
  const gateways = gatewaysOf(site, devices);
  const gatewayHeard = gateways.some((g) => g.lastSeenAt !== null);
  const connected = apts.filter(apartmentConnected).length;
  const mapped = apts.filter((a) => a.map !== null || a.draftMap !== null).length;
  const confirmed = apts.filter((a) => a.map !== null && a.draftMap === null).length;
  // Each confirmed map's ways out, checked on site and signed off (steps/exits.ts, vigil-cloud exits.rs).
  const exitsDone = apts.filter((a) => exitsConfirmed(commissioning, a.id)).length;
  // And their rooms checked for step-downs (steps/stepDowns.ts, vigil-cloud stepdowns.rs, ledger N-31).
  const stepsDone = apts.filter((a) => stepDownsConfirmed(commissioning, a.id)).length;
  const withResident = apts.filter((a) => a.resident !== null);
  const plansDone = withResident.filter(
    (a) => carePlanEntered(a.resident?.id ?? '', commissioning).length === CARE_PLAN_ITEMS.length,
  ).length;
  const staff = members?.filter((m) => m.role !== 'Family' && m.role !== 'Admin').length ?? 0;
  const live = apts.filter((a) => a.status === 'Live').length;

  const state: Record<StepKey, { done: boolean; summary: string }> = {
    home: {
      done: site !== null && n > 0,
      summary: site
        ? `${site.name} · ${count(site.units.length, 'wing')} · ${count(n, 'apartment')}`
        : 'Not started',
    },
    devices: {
      done: n > 0 && gatewayHeard && connected === n,
      summary:
        n === 0
          ? 'Add apartments first'
          : `${gatewayHeard ? 'Gateway online' : gateways.length ? 'Gateway not heard from yet' : 'No gateway yet'} · ${connected} of ${n} apartments connected`,
    },
    map: {
      done: n > 0 && mapped === n,
      summary: n === 0 ? 'Add apartments first' : `${mapped} of ${n} apartments mapped`,
    },
    review: {
      done: n > 0 && confirmed === n && exitsDone === n && stepsDone === n,
      summary:
        n === 0
          ? 'Add apartments first'
          : `${confirmed} of ${n} maps checked · ${exitsDone} of ${n} with every way out checked · ${stepsDone} of ${n} free of step-downs`,
    },
    residents: {
      done: n > 0 && withResident.length === n && plansDone === n,
      summary:
        n === 0
          ? 'Add apartments first'
          : `${withResident.length} of ${n} apartments have a resident · ${count(plansDone, 'care plan')} entered`,
    },
    staff: {
      done: staff > 0,
      summary:
        members === null
          ? 'Only a manager can see the staff list'
          : `${count(staff, 'care staff member')}`,
    },
    live: {
      done: n > 0 && live === n,
      summary: n === 0 ? 'Add apartments first' : `${live} of ${n} apartments live`,
    },
  };
  return STEPS.map((s) => ({ ...s, ...state[s.key] }));
}

/** The step to open when none is chosen: the first one not done (the last when all are). */
export function firstOpenStep(steps: readonly StepState[]): StepKey {
  return (steps.find((s) => !s.done) ?? steps[steps.length - 1])?.key ?? 'home';
}

export function isStepKey(v: string | null): v is StepKey {
  return STEPS.some((s) => s.key === v);
}
