/** Recessive chart furniture: solid 1 px gridlines, one axis line, muted tick labels. */
import type { LinearScale } from './scale';
import type { Tick } from './timeTicks';

const LABEL = { fill: 'var(--ink-muted)', fontSize: 11 } as const;

export interface YGridProps {
  ticks: readonly number[];
  y: LinearScale;
  x0: number;
  x1: number;
  format: (value: number) => string;
}

/** Horizontal gridlines with value labels left of the plot. */
export function YGrid({ ticks, y, x0, x1, format }: YGridProps) {
  return (
    <g aria-hidden>
      {ticks.map((value) => {
        const py = Math.round(y(value)) + 0.5;
        return (
          <g key={value}>
            <line x1={x0} x2={x1} y1={py} y2={py} stroke="var(--viz-grid)" strokeWidth={1} />
            <text
              x={x0 - 8}
              y={py}
              textAnchor="end"
              dominantBaseline="middle"
              className="tabular"
              {...LABEL}
            >
              {format(value)}
            </text>
          </g>
        );
      })}
    </g>
  );
}

export interface XAxisProps {
  ticks: readonly Tick[];
  x: LinearScale;
  y0: number;
  x0: number;
  x1: number;
}

/** Baseline axis with tick labels underneath. */
export function XAxis({ ticks, x, y0, x0, x1 }: XAxisProps) {
  const base = Math.round(y0) + 0.5;
  return (
    <g aria-hidden>
      <line x1={x0} x2={x1} y1={base} y2={base} stroke="var(--viz-axis)" strokeWidth={1} />
      {ticks.map((tick) => {
        const px = Math.round(x(tick.value)) + 0.5;
        if (px < x0 - 1 || px > x1 + 1) return null;
        return (
          <g key={tick.value}>
            <line x1={px} x2={px} y1={base} y2={base + 4} stroke="var(--viz-axis)" />
            <text x={px} y={base + 17} textAnchor="middle" className="tabular" {...LABEL}>
              {tick.label}
            </text>
          </g>
        );
      })}
    </g>
  );
}
