/** Numbers the Day panel shows that the day file does not already hold as one value. */
import type { ResidentDay } from '@/data/contract';

/**
 * Median of the seconds from an alarm episode opening to a carer arriving, over the
 * day's episodes a carer arrived at (the room node's own records, as the day file holds them).
 */
export function medianArrivalS(
  resident: ResidentDay,
): { seconds: number; answered: number } | null {
  const waits = (resident.episodes ?? [])
    .flatMap((e) => (e.arrivedT === null ? [] : [e.arrivedT - e.openedT]))
    .sort((a, b) => a - b);
  if (!waits.length) return null;
  const mid = waits.length >> 1;
  const seconds =
    waits.length % 2
      ? (waits[mid] as number)
      : ((waits[mid - 1] as number) + (waits[mid] as number)) / 2;
  return { seconds, answered: waits.length };
}
