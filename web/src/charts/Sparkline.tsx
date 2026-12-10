import { linePath, type ChartPoint } from './linePath';
import { extent, linearScale } from './scale';

export interface SparklineProps {
  points: readonly ChartPoint[];
  width?: number;
  height?: number;
  maxGap?: number;
  label: string;
}

/** A tiny trend line in the de-emphasis ink with the current value as an accent dot. */
export function Sparkline({ points, width = 120, height = 28, maxGap, label }: SparklineProps) {
  const last = points[points.length - 1];
  if (!last) return null;
  const xe = extent(points.map((p) => p.x)) ?? [0, 1];
  const ye = extent(points.map((p) => p.y)) ?? [0, 1];
  const pad = (ye[1] - ye[0]) * 0.15 || 1;
  const x = linearScale(xe, [3, width - 5]);
  const y = linearScale([ye[0] - pad, ye[1] + pad], [height - 3, 3]);
  return (
    <svg width={width} height={height} role="img" aria-label={label}>
      <path
        d={linePath(points, x, y, maxGap)}
        fill="none"
        stroke="var(--ink-muted)"
        strokeWidth={1.5}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <circle
        cx={x(last.x)}
        cy={y(last.y)}
        r={3}
        fill="var(--viz-series-1)"
        stroke="var(--viz-surface)"
        strokeWidth={1.5}
      />
    </svg>
  );
}
