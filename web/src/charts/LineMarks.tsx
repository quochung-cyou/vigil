import { areaPath, linePath, type ChartPoint } from './linePath';
import type { LinearScale } from './scale';
import { LINE_WIDTH, seriesColor, type SeriesSlot } from './series';

export interface LineSeries {
  id: string;
  label: string;
  slot: SeriesSlot;
  points: readonly ChartPoint[];
  /** Line width; defaults to the 2 px primary width. */
  width?: number;
  /** Draw a marker on every sample (sparse, irregular data). */
  showPoints?: boolean;
  /** A ~10 % wash under the line down to the baseline. */
  area?: boolean;
}

interface LineMarksProps {
  series: LineSeries;
  x: LinearScale;
  y: LinearScale;
  maxGap: number;
  baseline: number;
}

const SURFACE = 'var(--viz-surface)';

/** Marker: ≥ 8 px dot in the series colour with a 2 px surface ring. */
export function Marker({
  cx,
  cy,
  color,
  r = 4,
}: {
  cx: number;
  cy: number;
  color: string;
  r?: number;
}) {
  return <circle cx={cx} cy={cy} r={r} fill={color} stroke={SURFACE} strokeWidth={2} />;
}

export function LineMarks({ series, x, y, maxGap, baseline }: LineMarksProps) {
  const color = seriesColor(series.slot);
  const finite = series.points.filter((p) => Number.isFinite(p.y));
  return (
    <g>
      {series.area ? (
        <path d={areaPath(series.points, x, y, baseline, maxGap)} fill={color} opacity={0.1} />
      ) : null}
      <path
        d={linePath(series.points, x, y, maxGap)}
        fill="none"
        stroke={color}
        strokeWidth={series.width ?? LINE_WIDTH.primary}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      {series.showPoints
        ? finite.map((p) => <Marker key={p.x} cx={x(p.x)} cy={y(p.y)} color={color} />)
        : null}
    </g>
  );
}

interface EndLabelProps {
  series: LineSeries;
  x: LinearScale;
  y: LinearScale;
  format: (value: number) => string;
}

/** The one direct label: the last value of the series, in ink, beside its end marker. */
export function EndLabel({ series, x, y, format }: EndLabelProps) {
  const last = [...series.points].reverse().find((p) => Number.isFinite(p.y));
  if (!last) return null;
  const px = x(last.x);
  const py = y(last.y);
  return (
    <g>
      <Marker cx={px} cy={py} color={seriesColor(series.slot)} />
      <text
        x={px + 9}
        y={py}
        dominantBaseline="middle"
        fill="var(--ink-primary)"
        fontSize={12}
        fontWeight={600}
        className="tabular"
      >
        {format(last.y)}
      </text>
    </g>
  );
}
