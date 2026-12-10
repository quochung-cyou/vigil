/** Helpers for the opt-in GPU frame timer (GpuTimer.tsx). */

/** `?gpuTiming=1` in the hash-router query or the page query. */
export function gpuTimingRequested(hash: string, search: string): boolean {
  const query = hash.split('?')[1] ?? search.replace(/^\?/, '');
  return new URLSearchParams(query).get('gpuTiming') === '1';
}

/** Nearest-rank percentile of an unsorted sample; NaN when empty. */
export function percentileMs(samples: readonly number[], p: number): number {
  const s = [...samples].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.max(0, Math.ceil((p / 100) * s.length) - 1))] ?? Number.NaN;
}

/** The summary line the probe collects from the console. */
export function gpuTimingLine(samples: readonly number[]): string {
  return `gpu-timing: n=${samples.length} p50=${percentileMs(samples, 50).toFixed(2)}ms p95=${percentileMs(samples, 95).toFixed(2)}ms max=${Math.max(...samples).toFixed(2)}ms`;
}
