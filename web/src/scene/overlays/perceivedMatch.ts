/**
 * Pairing a person the camera model found with the person really there
 * (simulator truth, for display only): the nearest true person of the same
 * role group, resident or not. Allocation-free, called every frame.
 */
import type { PersonFrame, Role } from '@/data/contract';

/** Perceived and true positions closer than this read as the same place: no line is drawn. */
export const SAME_PLACE_M = 0.12;

export function matchTruth(
  people: readonly PersonFrame[],
  role: Role,
  x: number,
  y: number,
): PersonFrame | null {
  const resident = role === 'Resident';
  let best: PersonFrame | null = null;
  let bestD = Infinity;
  for (const p of people) {
    if ((p.role === 'Resident') !== resident) continue;
    const dx = p.position[0] - x;
    const dy = p.position[1] - y;
    const d = dx * dx + dy * dy;
    if (d < bestD) {
      bestD = d;
      best = p;
    }
  }
  return best;
}
