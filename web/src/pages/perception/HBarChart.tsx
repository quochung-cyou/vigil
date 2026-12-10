/**
 * Horizontal bars on one value axis, one or more series per row (grouped,
 * never stacked). Thin bars (≤ 12 px) with a 4 px rounded data end and a
 * square baseline; a 2 px surface gap between a row's bars; the value at
 * the tip of the series the story is about (`labelSeries`) only, the rest
 * in the hover tooltip and the table view. Rows can carry a tag (text, never
 * colour alone) and an emphasised label.
 */
import { useState, type KeyboardEvent } from 'react';
import { ChartTooltip } from '@/charts/ChartTooltip';
import { fittingTicks, linearScale, type Domain } from '@/charts/scale';
import { seriesColor, type SeriesSlot } from '@/charts/series';
import { useElementSize } from '@/ui/hooks/useElementSize';
import { useTextWidth, type LabelFont } from '@/ui/hooks/useTextWidth';
import styles from './charts.module.css';

export interface BarSeries {
  id: string;
  label: string;
  slot: SeriesSlot;
}

export interface BarRow {
  key: string;
  label: string;
  /** One value per series, in series order. */
  values: readonly number[];
  /** Short text after the label (e.g. "frozen", "night rule"). */
  tag?: string;
  emphasis?: boolean;
}

export interface HBarChartProps {
  series: readonly BarSeries[];
  rows: readonly BarRow[];
  domain: Domain;
  format: (v: number) => string;
  formatTick?: (v: number) => string;
  /** Series whose values are printed at the bar tips (default: the last). */
  labelSeries?: number;
  labelWidth?: number;
  ariaLabel: string;
  ticks?: number;
}

const BAR = 10;
const GAP = 2;
const ROW_PAD = 9;
const M = { top: 4, right: 44, bottom: 24 };
/** The tick labels' type, as charts.module.css .tick sets it: measured to space them. */
const TICK_FONT: LabelFont = { px: 11, weight: 400 };
/** The least gap between two tick labels, in px. */
const TICK_GAP = 8;

export function HBarChart({
  series,
  rows,
  domain,
  format,
  formatTick = format,
  labelSeries = series.length - 1,
  labelWidth = 128,
  ariaLabel,
  ticks = 5,
}: HBarChartProps) {
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const [active, setActive] = useState<number | null>(null);
  const textWidth = useTextWidth(TICK_FONT);
  const rowH = series.length * BAR + (series.length - 1) * GAP + ROW_PAD * 2;
  const height = M.top + rows.length * rowH + M.bottom;
  const x0 = labelWidth;
  const x1 = Math.max(x0 + 40, width - M.right);
  const x = linearScale(domain, [x0, x1]);
  // As many of `ticks` as leave every label its width and a gap: a phone's narrow axis takes fewer.
  const tickValues = fittingTicks(
    domain[0],
    domain[1],
    ticks,
    x1 - x0,
    (v) => textWidth(formatTick(v)) + TICK_GAP,
  );
  const base = x(Math.max(domain[0], Math.min(0, domain[1])));

  const onKeyDown = (e: KeyboardEvent<SVGSVGElement>) => {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
    if (!step || rows.length === 0) return;
    e.preventDefault();
    setActive((i) => ((i ?? -1) + step + rows.length) % rows.length);
  };

  const hovered = active === null ? undefined : rows[active];
  return (
    <div ref={ref} className={styles.chart} style={{ height }}>
      {width > 0 ? (
        <svg
          className={styles.svg}
          width={width}
          height={height}
          role="img"
          aria-label={ariaLabel}
          tabIndex={0}
          onKeyDown={onKeyDown}
          onBlur={() => setActive(null)}
          onMouseLeave={() => setActive(null)}
        >
          <g aria-hidden>
            {tickValues.map((v) => (
              <g key={v}>
                <line
                  x1={Math.round(x(v)) + 0.5}
                  x2={Math.round(x(v)) + 0.5}
                  y1={M.top}
                  y2={height - M.bottom}
                  stroke="var(--viz-grid)"
                />
                <text
                  x={x(v)}
                  y={height - M.bottom + 15}
                  textAnchor="middle"
                  className={styles.tick}
                >
                  {formatTick(v)}
                </text>
              </g>
            ))}
            <line
              x1={Math.round(base) + 0.5}
              x2={Math.round(base) + 0.5}
              y1={M.top}
              y2={height - M.bottom}
              stroke="var(--viz-axis)"
            />
          </g>
          {rows.map((row, r) => {
            const top = M.top + r * rowH;
            return (
              <g key={row.key} onMouseEnter={() => setActive(r)}>
                <rect
                  x={0}
                  y={top}
                  width={width}
                  height={rowH}
                  fill={active === r ? 'var(--hover-wash)' : 'transparent'}
                />
                <text
                  x={x0 - 10}
                  y={top + rowH / 2}
                  textAnchor="end"
                  dominantBaseline="middle"
                  className={row.emphasis ? styles.rowLabelStrong : styles.rowLabel}
                >
                  {row.label}
                  {row.tag ? <tspan className={styles.rowTag}>{` · ${row.tag}`}</tspan> : null}
                </text>
                {series.map((s, si) => {
                  const v = row.values[si] ?? 0;
                  const y = top + ROW_PAD + si * (BAR + GAP);
                  const end = x(v);
                  const w = Math.max(0, end - base);
                  const r4 = Math.min(4, w);
                  return (
                    <g key={s.id}>
                      <path
                        d={`M${base},${y}h${w - r4}a${r4},${r4} 0 0 1 ${r4},${r4}v${BAR - 2 * r4}a${r4},${r4} 0 0 1 ${-r4},${r4}h${-(w - r4)}z`}
                        fill={seriesColor(s.slot)}
                      />
                      {si === labelSeries ? (
                        <text
                          x={end + 6}
                          y={y + BAR / 2}
                          dominantBaseline="middle"
                          className={styles.valueLabel}
                        >
                          {format(v)}
                        </text>
                      ) : null}
                    </g>
                  );
                })}
              </g>
            );
          })}
        </svg>
      ) : null}
      {hovered && active !== null ? (
        <ChartTooltip
          x={x(Math.max(...hovered.values))}
          y={M.top + active * rowH}
          boxWidth={width}
          title={hovered.tag ? `${hovered.label} (${hovered.tag})` : hovered.label}
          rows={series.map((s, si) => ({
            key: s.id,
            label: s.label,
            value: format(hovered.values[si] ?? 0),
            color: seriesColor(s.slot),
            mark: 'dot' as const,
          }))}
        />
      ) : null}
    </div>
  );
}
