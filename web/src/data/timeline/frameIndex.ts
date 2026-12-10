/**
 * Binary search over time-stamped, ascending sequences (frames, events,
 * breathing samples). Every function is O(log n) and allocation-free.
 */

export interface Timed {
  readonly t: number;
}

/** Number of items with `t <= time` (i.e. the insertion point after equal keys). */
export function countAtOrBefore(items: readonly Timed[], time: number): number {
  let lo = 0;
  let hi = items.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if ((items[mid] as Timed).t <= time) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Number of items with `t < time`. */
export function countBefore(items: readonly Timed[], time: number): number {
  let lo = 0;
  let hi = items.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if ((items[mid] as Timed).t < time) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Index of the last item with `t <= time`, or -1 if every item is later. */
export function indexAtOrBefore(items: readonly Timed[], time: number): number {
  return countAtOrBefore(items, time) - 1;
}

/** Items with `start <= t <= end`, as a new array slice. */
export function sliceByTime<T extends Timed>(items: readonly T[], start: number, end: number): T[] {
  return items.slice(countBefore(items, start), countAtOrBefore(items, end));
}

export interface Bracket {
  /** Index of the frame at or before t (clamped into range). */
  readonly i0: number;
  /** Index of the following frame (equal to i0 at the ends). */
  readonly i1: number;
  /** Blend factor from i0 to i1, in [0, 1]. */
  readonly alpha: number;
}

/**
 * The two frames around `time` and the blend between them. Times before the
 * first frame or after the last clamp to that frame (alpha 0).
 * Returns null for an empty sequence.
 */
export function bracket(items: readonly Timed[], time: number): Bracket | null {
  const n = items.length;
  if (n === 0) return null;
  const i = indexAtOrBefore(items, time);
  if (i < 0) return { i0: 0, i1: 0, alpha: 0 };
  if (i >= n - 1) return { i0: n - 1, i1: n - 1, alpha: 0 };
  const t0 = (items[i] as Timed).t;
  const t1 = (items[i + 1] as Timed).t;
  const alpha = t1 > t0 ? (time - t0) / (t1 - t0) : 0;
  return { i0: i, i1: i + 1, alpha: Math.min(1, Math.max(0, alpha)) };
}

/** True when the sequence is sorted by non-decreasing `t`. */
export function isSortedByTime(items: readonly Timed[]): boolean {
  for (let i = 1; i < items.length; i++) {
    if ((items[i] as Timed).t < (items[i - 1] as Timed).t) return false;
  }
  return true;
}
