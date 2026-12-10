/**
 * What each care zone is for, in plain words, for every vigil-contract
 * ZoneKind (zoneWords.test.ts fails on a kind with no wording). The keep-out
 * kind exists, but the cloud refuses keep-outs until the robot enforces them
 * (N-32), so the review does not offer it (`ADDABLE`).
 */
import type { ZoneKind } from '@/data/contract';

export const ZONE_WORDS: Record<ZoneKind, { name: string; why: string }> = {
  BedExit: {
    name: 'Beside the bed',
    why: 'Getting up here at night tells staff the resident is out of bed.',
  },
  BathroomDoor: {
    name: 'The bathroom door',
    why: 'Times how long a bathroom visit takes, so a long one calls staff.',
  },
  ApartmentExit: {
    name: 'A way out of the apartment',
    why: 'Notices leaving the apartment at night: a door out, or a window with no secure measure.',
  },
  KeepOut: {
    name: 'Keep-out',
    why: 'Marks a place such as stairs or a shower step on the map.',
  },
};

export const KINDS = Object.keys(ZONE_WORDS) as ZoneKind[];

/** The kinds staff can add: no keep-out zone yet, which the cloud refuses (vigil-cloud zones.rs). */
export const ADDABLE: readonly ZoneKind[] = KINDS.filter((k) => k !== 'KeepOut');

/** A kind's words, or none for a kind this page does not know. */
export function kindWords(kind: string): { name: string; why: string } | null {
  const k = KINDS.find((x) => x === kind);
  return k ? ZONE_WORDS[k] : null;
}
