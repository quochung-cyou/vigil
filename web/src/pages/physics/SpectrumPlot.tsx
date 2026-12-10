import { XAxis, YGrid } from '@/charts/Axes';
import { ChartTooltip } from '@/charts/ChartTooltip';
import { Marker } from '@/charts/LineMarks';
import { areaPath, linePath, type ChartPoint } from '@/charts/linePath';
import { extent, linearScale, niceDomain, niceTicks } from '@/charts/scale';
import { seriesColor } from '@/charts/series';
import { useCrosshair } from '@/charts/useCrosshair';
import { formatNumber } from '@/lib/format';
import { useElementSize } from '@/ui/hooks/useElementSize';
import styles from './SpectrumPlot.module.css';

const formatRelative = (v: number) => formatNumber(v, 1);

export interface SpectrumPlotProps {
  points: readonly ChartPoint[];
  estimateBpm: number | null;
  truthBpm: number | null;
  height?: number;
}

const M = { top: 24, right: 14, bottom: 28, left: 44 };
const LABEL = { fontSize: 11, className: 'tabular' } as const;

/** One series (the PSD) with the estimate and the truth marked as labelled rules. */
export function SpectrumPlot({ points, estimateBpm, truthBpm, height = 150 }: SpectrumPlotProps) {
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const xe = extent(points.map((p) => p.x)) ?? [6, 60];
  // Points are relative to the peak (spectrum.ts), so the axis is 0..1.
  const yMax = niceDomain(0, 1, 2)[1];
  const x = linearScale(xe, [M.left, Math.max(M.left + 1, width - M.right)]);
  const y = linearScale([0, yMax], [height - M.bottom, M.top]);
  const hover = useCrosshair(points, x, M.left);
  const hovered = hover.index !== null ? points[hover.index] : undefined;
  const color = seriesColor(1);
  const x1 = width - M.right;
  const xTicks = niceTicks(xe[0], xe[1], 5).map((v) => ({ value: v, label: formatNumber(v, 0) }));
  const estimateBelow = estimateBpm !== null && truthBpm !== null && estimateBpm < truthBpm;

  const rule = (bpm: number, label: string, side: 'start' | 'end', strong: boolean) => {
    const px = x(bpm);
    return (
      <g pointerEvents="none">
        <line
          x1={px}
          x2={px}
          y1={M.top - 6}
          y2={height - M.bottom}
          stroke={strong ? 'var(--ink-primary)' : 'var(--ink-muted)'}
          strokeWidth={1}
        />
        <text
          x={side === 'start' ? px + 5 : px - 5}
          y={M.top - 10}
          textAnchor={side}
          fill={strong ? 'var(--ink-primary)' : 'var(--ink-muted)'}
          fontWeight={strong ? 600 : 400}
          {...LABEL}
        >
          {label}
        </text>
      </g>
    );
  };

  return (
    <div ref={ref} className={styles.plot} style={{ height }}>
      {width > 0 ? (
        <svg
          width={width}
          height={height}
          role="img"
          aria-label="Breathing power spectrum"
          tabIndex={0}
          onKeyDown={hover.onKeyDown}
          onBlur={hover.onBlur}
          className={styles.svg}
        >
          <YGrid ticks={niceTicks(0, yMax, 2)} y={y} x0={M.left} x1={x1} format={formatRelative} />
          <XAxis ticks={xTicks} x={x} y0={height - M.bottom} x0={M.left} x1={x1} />
          <path d={areaPath(points, x, y, 0)} fill={color} opacity={0.1} />
          <path
            d={linePath(points, x, y)}
            fill="none"
            stroke={color}
            strokeWidth={2}
            strokeLinejoin="round"
            strokeLinecap="round"
          />
          {/* The lower rule's label goes left of it, the higher one's right: they never meet. */}
          {truthBpm !== null
            ? rule(truthBpm, 'simulator truth', estimateBelow ? 'start' : 'end', false)
            : null}
          {estimateBpm !== null
            ? rule(
                estimateBpm,
                `${formatNumber(estimateBpm, 1)} /min`,
                estimateBelow ? 'end' : 'start',
                true,
              )
            : null}
          {hovered ? (
            <g pointerEvents="none">
              <line
                x1={x(hovered.x)}
                x2={x(hovered.x)}
                y1={M.top}
                y2={height - M.bottom}
                stroke="var(--ink-secondary)"
              />
              <Marker cx={x(hovered.x)} cy={y(hovered.y)} color={color} />
            </g>
          ) : null}
          <rect
            x={M.left}
            y={M.top}
            width={Math.max(0, x1 - M.left)}
            height={Math.max(0, height - M.top - M.bottom)}
            fill="transparent"
            onPointerMove={hover.onPointerMove}
            onPointerLeave={hover.onPointerLeave}
          />
        </svg>
      ) : null}
      {hovered ? (
        <ChartTooltip
          x={x(hovered.x)}
          y={M.top}
          boxWidth={width}
          title={`${formatNumber(hovered.x, 1)} breaths/min`}
          rows={[
            {
              key: 'p',
              label: 'power, relative to the peak',
              value: formatNumber(hovered.y, 2),
              color,
              mark: 'line',
            },
          ]}
        />
      ) : null}
    </div>
  );
}
