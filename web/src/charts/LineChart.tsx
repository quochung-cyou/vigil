import { XAxis, YGrid } from './Axes';
import { ChartTooltip, type TooltipRow } from './ChartTooltip';
import { bandPath, nearestIndex, type BandPoint } from './linePath';
import { EndLabel, LineMarks, Marker, type LineSeries } from './LineMarks';
import { extent, linearScale, niceDomain, niceTicks, type Domain } from './scale';
import { seriesColor, type SeriesSlot } from './series';
import type { Tick } from './timeTicks';
import { useCrosshair } from './useCrosshair';
import { useElementSize } from '@/ui/hooks/useElementSize';
import styles from './LineChart.module.css';

export type { LineSeries } from './LineMarks';
export type { BandPoint } from './linePath';

/** A shaded area between two values per x, drawn under the lines in a series slot's colour. */
export interface LineBand {
  id: string;
  slot: SeriesSlot;
  points: readonly BandPoint[];
}

export interface LineChartProps {
  /** At most three series, in their fixed slot order. The first anchors the crosshair. */
  series: readonly LineSeries[];
  /** Bands under the lines (e.g. the gap between an estimate and its truth); they break like lines. */
  bands?: readonly LineBand[];
  xDomain: Domain;
  yDomain?: Domain;
  /** Total height including the x-axis band. */
  height?: number;
  xTicks: (domain: Domain, plotWidth: number) => Tick[];
  formatX: (x: number) => string;
  formatY: (y: number) => string;
  /** Lines break where consecutive samples are further apart than this. */
  maxGap?: number;
  /** Id of the single series that gets a direct end label. */
  endLabelId?: string;
  /** Current playback time, drawn as a quiet vertical rule. */
  playheadX?: number | null;
  /** A reference rule (e.g. zero error). */
  referenceY?: number | null;
  /** Click on the plot (e.g. seek playback). */
  onPick?: (x: number) => void;
  ariaLabel: string;
  tooltipFooter?: (x: number) => string | undefined;
}

const M = { top: 10, bottom: 28, left: 44 };

export function LineChart(props: LineChartProps) {
  const { series, xDomain, height = 220, maxGap = Infinity, endLabelId, ariaLabel } = props;
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const right = endLabelId ? 52 : 16;
  const x = linearScale(xDomain, [M.left, Math.max(M.left + 1, width - right)]);
  const yExtent = extent(series.flatMap((s) => s.points.map((p) => p.y))) ?? [0, 1];
  const yDomain = props.yDomain ?? niceDomain(yExtent[0], yExtent[1], 4, 0.08);
  const y = linearScale(yDomain, [height - M.bottom, M.top]);
  const anchor = series[0]?.points ?? [];
  const hover = useCrosshair(anchor, x, M.left);
  const hovered = hover.index !== null ? anchor[hover.index] : undefined;
  const plotW = Math.max(0, width - right - M.left);
  const referenceY = props.referenceY ?? null;
  const playheadX = props.playheadX ?? null;

  const rows: TooltipRow[] = hovered
    ? series.flatMap((s) => {
        const p = s.points[nearestIndex(s.points, hovered.x)];
        if (!p || Math.abs(p.x - hovered.x) > maxGap / 2 || !Number.isFinite(p.y)) return [];
        return [
          {
            key: s.id,
            label: s.label,
            value: props.formatY(p.y),
            color: seriesColor(s.slot),
            mark: 'line' as const,
          },
        ];
      })
    : [];

  return (
    <div ref={ref} className={styles.chart} style={{ height }}>
      {width > 0 ? (
        <svg
          width={width}
          height={height}
          role="img"
          aria-label={ariaLabel}
          tabIndex={0}
          onKeyDown={hover.onKeyDown}
          onBlur={hover.onBlur}
          className={styles.svg}
        >
          <YGrid
            ticks={niceTicks(yDomain[0], yDomain[1], 4)}
            y={y}
            x0={M.left}
            x1={M.left + plotW}
            format={props.formatY}
          />
          <XAxis
            ticks={props.xTicks(xDomain, plotW)}
            x={x}
            y0={height - M.bottom}
            x0={M.left}
            x1={M.left + plotW}
          />
          {referenceY !== null ? (
            <line
              x1={M.left}
              x2={M.left + plotW}
              y1={y(referenceY)}
              y2={y(referenceY)}
              stroke="var(--ink-muted)"
              strokeWidth={1}
            />
          ) : null}
          {playheadX !== null ? (
            <line
              x1={x(playheadX)}
              x2={x(playheadX)}
              y1={M.top}
              y2={height - M.bottom}
              stroke="var(--hairline-strong)"
              strokeWidth={1}
            />
          ) : null}
          {(props.bands ?? []).map((b) => (
            <path
              key={b.id}
              d={bandPath(b.points, x, y, maxGap)}
              fill={seriesColor(b.slot)}
              opacity={0.18}
              data-band={b.id}
            />
          ))}
          {series.map((s) => (
            <LineMarks key={s.id} series={s} x={x} y={y} maxGap={maxGap} baseline={yDomain[0]} />
          ))}
          {series
            .filter((s) => s.id === endLabelId)
            .map((s) => (
              <EndLabel key={s.id} series={s} x={x} y={y} format={props.formatY} />
            ))}
          {hovered ? (
            <g pointerEvents="none">
              <line
                x1={x(hovered.x)}
                x2={x(hovered.x)}
                y1={M.top}
                y2={height - M.bottom}
                stroke="var(--ink-secondary)"
                strokeWidth={1}
              />
              {series.map((s) => {
                const p = s.points[nearestIndex(s.points, hovered.x)];
                return p && rows.some((r) => r.key === s.id) ? (
                  <Marker key={s.id} cx={x(p.x)} cy={y(p.y)} color={seriesColor(s.slot)} />
                ) : null;
              })}
            </g>
          ) : null}
          <rect
            x={M.left}
            y={M.top}
            width={plotW}
            height={Math.max(0, height - M.top - M.bottom)}
            fill="transparent"
            onPointerMove={hover.onPointerMove}
            onPointerLeave={hover.onPointerLeave}
            onClick={hovered && props.onPick ? () => props.onPick?.(hovered.x) : undefined}
            style={{ cursor: props.onPick ? 'pointer' : 'crosshair' }}
          />
        </svg>
      ) : null}
      {hovered && rows.length ? (
        <ChartTooltip
          x={x(hovered.x)}
          y={M.top}
          boxWidth={width}
          title={props.formatX(hovered.x)}
          rows={rows}
          footer={props.tooltipFooter?.(hovered.x)}
        />
      ) : null}
    </div>
  );
}
