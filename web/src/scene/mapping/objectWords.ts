/**
 * The robot's map in plain words, for the onboarding steps and their 3D
 * labels: furniture and room kinds as a care-home manager says them, and
 * how sure the robot is of each object (MappedFurniture, ReplayObject).
 */
import type { FurnitureKind, MappedFurniture, ReplayObject, RoomKind } from '@/data/contract';

export const FURNITURE_WORDS: Record<FurnitureKind, string> = {
  Bed: 'Bed',
  Nightstand: 'Bedside table',
  Armchair: 'Armchair',
  Wheelchair: 'Wheelchair',
  Walker: 'Walking frame',
  Wardrobe: 'Wardrobe',
  Table: 'Table',
  DiningChair: 'Chair',
  Sofa: 'Sofa',
  Toilet: 'Toilet',
  Sink: 'Washbasin',
  Plant: 'Plant',
  FloorLamp: 'Floor lamp',
  RobotDock: 'Robot dock',
};

export const ROOM_WORDS: Record<RoomKind, string> = {
  Bedroom: 'Bedroom',
  Bathroom: 'Bathroom',
  Living: 'Living room',
  Hallway: 'Hallway',
};

/** Below this fit an object is marked for the manager to confirm, when the replay does not say (MAPPING's rule) [D]. */
export const CONFIRM_BELOW = 0.5;

/** Does the manager need to confirm what this object is? The replay's flag, else the map's own fit and runner-up. */
export function needsConfirmation(f: MappedFurniture, o: ReplayObject | null): boolean {
  return o ? o.needsConfirmation : f.kindScore < CONFIRM_BELOW || f.alternative !== null;
}

/** "Bed", or "Bed or sofa?" when the robot is not sure. */
export function objectTitle(kind: FurnitureKind, f: MappedFurniture, unsure: boolean): string {
  if (!unsure) return FURNITURE_WORDS[kind];
  return f.alternative && f.alternative !== kind
    ? `${FURNITURE_WORDS[kind]} or ${FURNITURE_WORDS[f.alternative].toLowerCase()}?`
    : `${FURNITURE_WORDS[kind]}?`;
}

/** How the robot measured it, in a line. */
export function objectCaption(f: MappedFurniture): string {
  const [w, d, h] = f.item.sizeM;
  const size = `${w.toFixed(2)} × ${d.toFixed(2)} m`;
  const height = f.heightMeasured ? `${h.toFixed(2)} m tall` : 'shown at a typical height';
  const fit = `fits a ${FURNITURE_WORDS[f.item.kind].toLowerCase()} ${Math.round(f.kindScore * 100)} %`;
  const close = f.alternative
    ? `, close to a ${FURNITURE_WORDS[f.alternative].toLowerCase()} too`
    : '';
  return `${size}, ${height} · ${fit}${close}`;
}
