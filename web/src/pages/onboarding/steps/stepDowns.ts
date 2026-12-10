/**
 * "No step-downs in robot zones confirmed" (vigil-cloud stepdowns.rs,
 * docs/CLOUD.md, ledger N-31): the robot's cliff stop does not reliably
 * detect its design drop, so the installer checks on site that no room the
 * robot drives (every room of the confirmed map) has a step-down, and that
 * every threshold on its routes is removed. A room with a step-down cannot
 * be ticked, so the apartment cannot go live with the robot. The cloud
 * checks the value against the map's rooms; these helpers only build it.
 */
import type {
  ApartmentStepDowns,
  CommissioningView,
  StepDownsConfirmedValue,
} from '@/data/contract';

/** Why a room with a step-down stops going live, as the page says it. */
export const NO_ROBOT_WITH_A_STEP_DOWN =
  'The robot cannot go live in an apartment with a step-down in a room it drives.';

/** An apartment's rooms on the record, or null (a Demo snapshot from before has none). */
export function stepDownsOf(
  comm: CommissioningView | null,
  apartmentId: string,
): ApartmentStepDowns | null {
  return (comm?.stepDowns ?? []).find((s) => s.apartmentId === apartmentId) ?? null;
}

/** The apartment's rooms are confirmed free of step-downs: the item for its confirmed map is signed off. */
export function stepDownsConfirmed(comm: CommissioningView | null, apartmentId: string): boolean {
  return stepDownsOf(comm, apartmentId)?.status === 'SignedOff';
}

/**
 * The value to submit, or what is still missing in words: every room ticked
 * (none is ticked until the installer ticks it), the thresholds removed, and
 * who checked.
 */
export function stepDownsValue(
  sd: ApartmentStepDowns,
  ticked: ReadonlySet<string>,
  thresholdsRemoved: boolean,
  checkedBy: string,
): StepDownsConfirmedValue | string {
  if (sd.mapId === null || sd.version === null) return 'Confirm the apartment’s map first.';
  if (sd.rooms.length === 0) return 'The confirmed map has no rooms to check.';
  const open = sd.rooms.filter((r) => !ticked.has(r.roomId));
  if (open.length > 0)
    return `Tick each room once you have seen it has no step-down: ${open.map((r) => r.label).join(', ')}. ${NO_ROBOT_WITH_A_STEP_DOWN}`;
  if (!thresholdsRemoved) return 'Remove every threshold on the robot’s routes, then tick it.';
  if (!checkedBy.trim()) return 'Say who checked the rooms on site.';
  return {
    mapId: sd.mapId,
    version: sd.version,
    rooms: sd.rooms.map((r) => ({ roomId: r.roomId, noStepDown: true })),
    thresholdsRemoved: true,
    checkedBy: checkedBy.trim(),
  };
}
