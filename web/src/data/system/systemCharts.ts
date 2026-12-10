/**
 * Chart data for the System page's panels, from the QNX evidence only:
 *  - the per-call distribution of a recorded link's round trip and handler
 *    time (calls.json: one value per recorded call), as the share of calls
 *    per log-spaced bin;
 *  - the message-passing benchmark's round trip against payload size per
 *    node (bench.json in summary.messagePassing);
 *  - the care events of the Linux and the QNX open loop paired across the
 *    two lanes, on the time axis of the recording they replayed (events.json).
 * Pure.
 */
import { fittingTicks } from '@/charts/scale';
import type { MessagePassingBench, RunEvent, RunEvents } from '@/data/qnx/qnxEvidence';

export interface ChartPoint {
  x: number;
  y: number;
}

/** Bins per decade of the distribution [D]: fine enough to show the two QEMU modes. */
export const BINS_PER_DECADE = 10;

/** The decade range [lo, hi] (log10 µs) that holds every positive value. */
export function decadeRange(values: ArrayLike<number>): [number, number] {
  let lo = Infinity;
  let hi = -Infinity;
  for (let i = 0; i < values.length; i++) {
    const v = values[i] as number;
    if (!(v > 0)) continue;
    const l = Math.log10(v);
    if (l < lo) lo = l;
    if (l > hi) hi = l;
  }
  if (!Number.isFinite(lo)) return [0, 1];
  return [Math.floor(lo), Math.max(Math.floor(lo) + 1, Math.ceil(hi))];
}

/**
 * Share of calls (%) per log10 bin over `range`, one point per bin centre
 * (x = log10 µs). Values ≤ 0 are not counted; the shares of counted calls sum to 100.
 */
export function logHistogram(values: ArrayLike<number>, range: [number, number], perDecade = BINS_PER_DECADE): ChartPoint[] {
  const bins = Math.max(1, Math.round((range[1] - range[0]) * perDecade));
  const counts = new Array<number>(bins).fill(0);
  let n = 0;
  for (let i = 0; i < values.length; i++) {
    const v = values[i] as number;
    if (!(v > 0)) continue;
    const k = Math.floor((Math.log10(v) - range[0]) * perDecade);
    const bin = Math.min(bins - 1, Math.max(0, k));
    counts[bin] = (counts[bin] ?? 0) + 1;
    n += 1;
  }
  return counts.map((c, k) => ({ x: range[0] + (k + 0.5) / perDecade, y: n > 0 ? (100 * c) / n : 0 }));
}

/** Ticks at every decade of a log10 axis. */
export function decadeTicks(domain: readonly [number, number], label: (us: number) => string) {
  const out: { value: number; label: string }[] = [];
  for (let d = Math.ceil(domain[0]); d <= Math.floor(domain[1]); d++) out.push({ value: d, label: label(10 ** d) });
  return out;
}

export interface EventPair {
  /** Index in the Linux lane and in the QNX lane, or null when that lane has no partner. */
  linux: number | null;
  qnx: number | null;
  /** QNX time minus Linux time, seconds (null for an unmatched event). */
  dtS: number | null;
}

/**
 * Pairs each Linux event with the QNX event of the same kind, source and message
 * nearest in time (each used once), in the order of the Linux lane; the rest are
 * unmatched. Times are what each OS recorded.
 */
export function eventPairs(linux: readonly RunEvent[], qnx: readonly RunEvent[]): EventPair[] {
  const used = new Set<number>();
  const same = (a: RunEvent, b: RunEvent) => a.kind === b.kind && a.source === b.source && a.message === b.message;
  const pairs: EventPair[] = linux.map((a, i) => {
    let best = -1;
    for (let j = 0; j < qnx.length; j++) {
      const b = qnx[j] as RunEvent;
      if (used.has(j) || !same(a, b)) continue;
      if (best < 0 || Math.abs(b.t - a.t) < Math.abs((qnx[best] as RunEvent).t - a.t)) best = j;
    }
    if (best < 0) return { linux: i, qnx: null, dtS: null };
    used.add(best);
    return { linux: i, qnx: best, dtS: (qnx[best] as RunEvent).t - a.t };
  });
  qnx.forEach((_, j) => {
    if (!used.has(j)) pairs.push({ linux: null, qnx: j, dtS: null });
  });
  return pairs;
}

export interface LaneAxis {
  /** The axis's length, s: the recording the open loops replayed (events.json durationS). */
  durationS: number;
  ticks: number[];
  /** A time's offset along the axis, px. */
  at: (t: number) => number;
}

/**
 * The event lanes' time axis, `px` long: the open loops' own run, 0 to the length of the
 * recording both replayed (the site's night, 1080 s, had held the 420 s run in a fifth of
 * it, #266), with as many of `count` intervals as leave each tick label its `room`.
 */
export function laneAxis(
  events: RunEvents,
  px: number,
  count: number,
  room: (t: number) => number,
): LaneAxis {
  const { durationS } = events;
  return {
    durationS,
    ticks: fittingTicks(0, durationS, count, px, room),
    at: (t) => (t / durationS) * px,
  };
}

export interface BenchLine {
  node: string;
  /** x = log2 payload bytes, y = round trip p50, µs. */
  points: ChartPoint[];
}

/** Round trip p50 against payload size, one line per node, payloads ascending. */
export function benchLines(bench: readonly MessagePassingBench[]): BenchLine[] {
  const nodes = [...new Set(bench.map((b) => b.node))];
  return nodes.map((node) => ({
    node,
    points: bench
      .filter((b) => b.node === node)
      .sort((a, b) => a.payloadBytes - b.payloadBytes)
      .map((b) => ({ x: Math.log2(b.payloadBytes), y: b.roundTrip.p50Us })),
  }));
}
