/** Number formats of the System page: durations in µs/ms, sizes in KiB/MiB. */

/** 3.385 → "3.4 µs", 148.354 → "148 µs", 2405.03 → "2.41 ms", 1112988 → "1.11 s". */
export function formatUs(us: number): string {
  if (us >= 1e6) return `${(us / 1e6).toPrecision(3)} s`;
  if (us >= 1000) return `${(us / 1000).toPrecision(3)} ms`;
  if (us >= 100) return `${Math.round(us)} µs`;
  if (us >= 10) return `${us.toFixed(1)} µs`;
  return `${us.toFixed(2)} µs`;
}

/** 2760 → "2.7 MiB", 512 → "512 KiB". */
export function formatKiB(k: number): string {
  return k >= 1024 ? `${(k / 1024).toFixed(1)} MiB` : `${Math.round(k)} KiB`;
}

/** 16 → "16 B", 1024 → "1 KiB", 16384 → "16 KiB". */
export function formatBytes(b: number): string {
  return b >= 1024 ? `${b / 1024} KiB` : `${b} B`;
}
