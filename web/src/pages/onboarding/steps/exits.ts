/**
 * "Exits confirmed" (vigil-cloud exits.rs, docs/CLOUD.md, ledger N-22): the
 * installer confirms on site every way out of an apartment against its
 * confirmed map: each exit door with its zone, and each ground-floor
 * bedroom window with its secure measure (Approved Document O 3.7) or, with
 * none, the exit zone that watches it. The cloud's commissioning record
 * (`CommissioningView.exits`) says which door and window is confirmed;
 * anything else is UNWATCHED. The cloud checks the value against the map's
 * zones and refuses what does not fit; these helpers only build it.
 */
import type {
  ApartmentExits,
  CommissioningView,
  ExitsConfirmedValue,
  SecureMeasure,
  WindowCheck,
} from '@/data/contract';

/** A secure measure in words (ADO 3.7), and none. */
export const SECURE_MEASURE_WORDS: Record<SecureMeasure, string> = {
  LockableLouvredShutters: 'Lockable louvred shutters',
  Grilles: 'Grilles',
  Railings: 'Railings',
  NoSecureMeasure: 'No secure measure',
};

export const SECURE_MEASURES = Object.keys(SECURE_MEASURE_WORDS) as SecureMeasure[];

/** One window as the installer is entering it: nothing chosen until they choose. */
export interface WindowDraft {
  name: string;
  measure: SecureMeasure | null;
  /** With no secure measure: the exit zone that watches it. */
  zoneId: string | null;
}

/**
 * An apartment's exits on the commissioning record, or null where there is
 * none (a Demo snapshot exported before exits were recorded has no `exits`).
 */
export function exitsOf(
  comm: CommissioningView | null,
  apartmentId: string,
): ApartmentExits | null {
  return (comm?.exits ?? []).find((e) => e.apartmentId === apartmentId) ?? null;
}

/** The apartment's exits are confirmed: the item for its confirmed map is signed off. */
export function exitsConfirmed(comm: CommissioningView | null, apartmentId: string): boolean {
  return exitsOf(comm, apartmentId)?.status === 'SignedOff';
}

/** The windows of the current record, to start the form from (empty before any). */
export function draftsOf(ex: ApartmentExits): WindowDraft[] {
  return ex.windows.map((w) => ({ name: w.name, measure: w.secureMeasure, zoneId: w.exitZoneId }));
}

/**
 * The value to submit, or what is still missing in words. The doors are
 * every exit zone of the confirmed map that watches no window.
 */
export function exitsValue(
  ex: ApartmentExits,
  windows: readonly WindowDraft[],
  noWindows: boolean,
  confirmedBy: string,
): ExitsConfirmedValue | string {
  if (ex.mapId === null || ex.version === null) return 'Confirm the apartment’s map first.';
  if (noWindows && windows.length > 0)
    return 'Windows are listed: untick “no ground-floor bedroom window”, or remove them.';
  if (!noWindows && windows.length === 0)
    return 'List each ground-floor bedroom window, or tick that the apartment has none.';
  const checks: WindowCheck[] = [];
  for (const w of windows) {
    const name = w.name.trim();
    if (!name) return 'Name each window.';
    if (w.measure === null) return `Say what secures “${name}”, or that nothing does.`;
    if (w.measure === 'NoSecureMeasure' && !w.zoneId)
      return `“${name}” has no secure measure: pick the exit zone that watches it.`;
    checks.push({
      name,
      secureMeasure: w.measure,
      exitZoneId: w.measure === 'NoSecureMeasure' ? w.zoneId : null,
    });
  }
  const watching = new Set(checks.flatMap((w) => (w.exitZoneId ? [w.exitZoneId] : [])));
  const doors = ex.zones.filter((z) => !watching.has(z.zoneId));
  if (doors.length === 0)
    return 'No door out is left: every apartment has its entrance. Add its exit zone to a new map version.';
  if (!confirmedBy.trim()) return 'Say who checked the doors and windows on site.';
  return {
    mapId: ex.mapId,
    version: ex.version,
    doors: doors.map((z) => ({
      zoneId: z.zoneId,
      label: z.label,
      polygon: z.polygon,
      origin: z.origin,
    })),
    windows: checks,
    noGroundFloorBedroomWindows: noWindows,
    confirmedBy: confirmedBy.trim(),
  };
}
