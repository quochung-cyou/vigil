/**
 * Ticks for a recording-time axis, placed on round wall-clock times
 * (e.g. every 30 s or every minute past the hour), not on round offsets.
 */
import { formatClock } from '@/lib/format';
import type { Domain } from './scale';

export interface Tick {
  value: number;
  label: string;
}

const STEPS_S = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200];

export function clockStep(spanS: number, count: number): number {
  const target = spanS / Math.max(1, count);
  return STEPS_S.find((s) => s >= target) ?? (STEPS_S[STEPS_S.length - 1] as number);
}

/**
 * Ticks for recording times in `domain` (seconds since t = 0), labelled with
 * the wall clock. Labels show seconds only when the step is below a minute.
 */
export function clockTicks(domain: Domain, startClockS: number, count = 6): Tick[] {
  const [t0, t1] = domain;
  if (!(t1 > t0)) return [];
  const step = clockStep(t1 - t0, count);
  const firstClock = Math.ceil((startClockS + t0) / step) * step;
  const ticks: Tick[] = [];
  for (let clock = firstClock; clock <= startClockS + t1 + 1e-6; clock += step) {
    ticks.push({ value: clock - startClockS, label: formatClock(clock, step < 60) });
  }
  return ticks;
}
