/** SVG path data for line and area marks, with gaps where data is missing. */

export interface ChartPoint {
  readonly x: number;
  readonly y: number;
}

type Project = (value: number) => number;

/**
 * Split points (ascending x) into runs; a new run starts where the x gap
 * exceeds `maxGap` or a y value is not finite.
 */
export function splitRuns<P extends ChartPoint>(points: readonly P[], maxGap = Infinity): P[][] {
  const runs: P[][] = [];
  let run: P[] = [];
  let prev: P | null = null;
  for (const p of points) {
    if (!Number.isFinite(p.y)) {
      if (run.length) runs.push(run);
      run = [];
      prev = null;
      continue;
    }
    if (prev && p.x - prev.x > maxGap) {
      runs.push(run);
      run = [];
    }
    run.push(p);
    prev = p;
  }
  if (run.length) runs.push(run);
  return runs;
}

const r = (v: number) => Math.round(v * 10) / 10;

export function linePath(
  points: readonly ChartPoint[],
  x: Project,
  y: Project,
  maxGap = Infinity,
): string {
  return splitRuns(points, maxGap)
    .map((run) => run.map((p, i) => `${i === 0 ? 'M' : 'L'}${r(x(p.x))},${r(y(p.y))}`).join(''))
    .join('');
}

/** Closed area between the line and a baseline y value, per run. */
export function areaPath(
  points: readonly ChartPoint[],
  x: Project,
  y: Project,
  baseline: number,
  maxGap = Infinity,
): string {
  const yb = r(y(baseline));
  return splitRuns(points, maxGap)
    .map((run) => {
      const first = run[0];
      const last = run[run.length - 1];
      if (!first || !last) return '';
      const top = run.map((p) => `L${r(x(p.x))},${r(y(p.y))}`).join('');
      return `M${r(x(first.x))},${yb}${top}L${r(x(last.x))},${yb}Z`;
    })
    .join('');
}

/** One x with the band's lower and upper value there. */
export interface BandPoint {
  readonly x: number;
  readonly lo: number;
  readonly hi: number;
}

/**
 * Closed area between two values per x (e.g. an estimate and its truth), per
 * run: along the upper values, back along the lower ones. Runs break like
 * lines (x gaps over `maxGap`, non-finite values).
 */
export function bandPath(
  points: readonly BandPoint[],
  x: Project,
  y: Project,
  maxGap = Infinity,
): string {
  const asLine = points.map((p) => ({
    x: p.x,
    y: Number.isFinite(p.lo) && Number.isFinite(p.hi) ? p.hi : NaN,
    lo: p.lo,
  }));
  return splitRuns(asLine, maxGap)
    .map((run) => {
      const top = run.map((p, i) => `${i === 0 ? 'M' : 'L'}${r(x(p.x))},${r(y(p.y))}`).join('');
      const bottom = [...run]
        .reverse()
        .map((p) => `L${r(x(p.x))},${r(y(p.lo))}`)
        .join('');
      return `${top}${bottom}Z`;
    })
    .join('');
}

/** Index of the point whose x is nearest to `x` (points ascending by x); -1 if empty. */
export function nearestIndex(points: readonly ChartPoint[], x: number): number {
  if (points.length === 0) return -1;
  let lo = 0;
  let hi = points.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if ((points[mid] as ChartPoint).x < x) lo = mid + 1;
    else hi = mid;
  }
  const prev = points[lo - 1];
  const here = points[lo] as ChartPoint;
  return prev && Math.abs(prev.x - x) <= Math.abs(here.x - x) ? lo - 1 : lo;
}
