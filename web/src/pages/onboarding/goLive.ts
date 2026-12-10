/**
 * What still stops an apartment going live, in plain words and grouped by
 * who does it: each commissioning category (vigil-cloud commissioning.rs)
 * mapped to the wizard step that supplies it, to the installer (on-site
 * measurements), or to the Vigil release in use. The categories and their
 * sign-off roles are the cloud's; only the words and the grouping are here.
 */
import type { CategorySpec, DataCategory } from '@/data/contract';
import type { StepKey } from './progress';

export type Where = StepKey | 'installer' | 'release';

/**
 * The categories the cloud's catalogue marks retired (`CategorySpec.retired`):
 * the walking aid hitch, since robot walker delivery was descoped
 * (2026-11-15). Named here as well because a Demo snapshot exported before
 * the retirement has no `retired` flag and still lists the hitch as missing.
 */
export const RETIRED = ['WalkerHitch'] as const satisfies readonly DataCategory[];

/** A category still in use. */
export type ActiveCategory = Exclude<DataCategory, (typeof RETIRED)[number]>;

export function isActive(c: DataCategory): c is ActiveCategory {
  return !(RETIRED as readonly DataCategory[]).includes(c);
}

/** The catalogue entries offered for recording: none retired (by the cloud's flag, or by name). */
export function offered(catalogue: readonly CategorySpec[]): CategorySpec[] {
  return catalogue.filter((s) => !s.retired && isActive(s.category));
}

export const WHERE: Record<ActiveCategory, { where: Where; words: string }> = {
  // Confirming a map signs only its zones (vigil-cloud confirm_map, ledger N-35): the rooms, furniture
  // and robot map it records are signed off by the manager separately, in the full checklist. It records
  // no care places: staff enter them for the confirmed map (vigil-cloud places.rs).
  BuildingLayout: {
    where: 'review',
    words: 'The apartment’s rooms from its map, signed off by the manager separately',
  },
  Furniture: {
    where: 'review',
    words: 'Its furniture from the map, signed off by the manager separately',
  },
  Zones: { where: 'review', words: 'Its care zones, confirmed' },
  CarePlaces: {
    where: 'review',
    words: 'The robot’s dock and bedside places, entered by staff for the confirmed map',
  },
  CommonAreas: { where: 'review', words: 'The home’s shared rooms, from a map' },
  RobotMap: {
    where: 'review',
    words: 'The robot’s map for finding its way, signed off by the manager separately',
  },
  SensorPlacement: { where: 'installer', words: 'Where each room sensor is mounted, measured' },
  CameraCalibration: { where: 'installer', words: 'Each room sensor’s camera, calibrated' },
  SensorRadiometry: { where: 'installer', words: 'Each camera’s night image, checked' },
  IrIllumination: { where: 'installer', words: 'The room’s night lighting, measured' },
  SurfaceProperties: { where: 'installer', words: 'The room’s surfaces, measured' },
  RadarConfiguration: {
    where: 'devices',
    words: 'The room sensor’s radar settings, reported by the sensor',
  },
  ResidentProfile: { where: 'residents', words: 'The resident’s profile' },
  ResidentPhysiology: { where: 'residents', words: 'The resident’s height and usual breathing' },
  DailyRoutines: { where: 'residents', words: 'The resident’s daily routine' },
  StaffRoster: { where: 'staff', words: 'Who works which shift' },
  StaffResponse: { where: 'live', words: 'How quickly staff answer, from the first weeks' },
  DispatchPolicy: { where: 'staff', words: 'How a call reaches staff' },
  StaffApp: { where: 'staff', words: 'Staff with the app, ready for calls' },
  AlarmThresholds: { where: 'residents', words: 'Their night times and alerts, signed by a nurse' },
  PerceptionThresholds: { where: 'release', words: 'Detection settings of the Vigil release' },
  PerceptionModel: {
    where: 'release',
    words: 'The Vigil release’s detection model and its site test',
  },
  RiskObjective: { where: 'release', words: 'The release’s risk analysis' },
  DeviceIds: { where: 'devices', words: 'Every device paired' },
  NetworkSecurity: { where: 'devices', words: 'The gateway’s network check' },
  ProcessScheduling: { where: 'devices', words: 'The devices’ software, reported by them' },
  RobotLimits: { where: 'devices', words: 'The robot’s speed limits, reported by it' },
  RobotProgramme: { where: 'residents', words: 'When the robot does its rounds' },
  ClockTimezone: { where: 'home', words: 'The home’s clock and time zone' },
  Consent: { where: 'residents', words: 'Consent, from the resident or their representative' },
  FloorReflectance: {
    where: 'installer',
    words: 'The floors, measured for the robot’s drop sensors',
  },
  ExitsConfirmed: {
    where: 'review',
    words: 'Every door out and each ground-floor bedroom window, checked on site',
  },
  StepDownsConfirmed: {
    where: 'review',
    words: 'No step-downs in the rooms the robot drives, checked on site',
  },
};

export const WHERE_WORDS: Record<Where, string> = {
  home: 'Step 1, the home',
  devices: 'Step 2, the devices',
  map: 'Step 3, mapping',
  review: 'Step 4, the map',
  residents: 'Step 5, residents',
  staff: 'Step 6, staff',
  live: 'Once live',
  installer: 'Your installer, on site',
  release: 'Vigil, with the release',
};

/**
 * An apartment's blockers grouped by who supplies them, in the wizard's
 * order. A retired category never blocks (the cloud no longer lists one;
 * an older Demo snapshot may).
 */
export function groupBlockers(
  missing: readonly DataCategory[],
): { where: Where; items: ActiveCategory[] }[] {
  const active = missing.filter(isActive);
  const order: Where[] = [
    'home',
    'devices',
    'map',
    'review',
    'residents',
    'staff',
    'installer',
    'release',
    'live',
  ];
  return order
    .map((where) => ({ where, items: active.filter((c) => WHERE[c].where === where) }))
    .filter((g) => g.items.length > 0);
}
