/**
 * One series of columns on one value axis: a histogram (adjacent bins with a
 * 2 px surface gap) or a few labelled categories. 4 px rounded caps, square
 * at the baseline, ≤ 24 px wide; values on the caps only where asked
 * (`labelled`); vertical reference lines with direct labels (p50, p95);
 * a hover tooltip per column.
 */
import { useState, type KeyboardEvent } from 'react';
import { ChartTooltip } from '@/charts/ChartTooltip';
import { linearScale, niceDomain, niceTicks } from '@/charts/scale';
import { seriesColor, type SeriesSlot } from '@/charts/series';
import { useElementSize } from '@/ui/hooks/useElementSize';
import { useTextWidth, type LabelFont } from '@/ui/hooks/useTextWidth';
import styles from './charts.module.css';
import { REF_PAD, REF_ROW, referenceSpots } from './referenceLabels';

export interface Column {
  key: string;
  /** Axis label under the column (omit for histogram bins: the x axis carries the values). */
  label?: string;
  value: number;
  title: string;
  /** Print the value on the cap. */
  labelled?: boolean;
  /** Second line under the axis label (cut to the column's slot; whole in its tooltip). */
  caption?: string;
}

export interface ReferenceLine {
  key: string;
  /** Position in column units: column i spans [i, i + 1). */
  at: number;
  label: string;
}

export interface ColumnChartProps {
  columns: readonly Column[];
  slot?: SeriesSlot;
  seriesLabel: string;
  format: (v: number) => string;
  height?: number;
  /** Histogram x-axis ticks: label at column boundary i. */
  xTicks?: readonly { at: number; label: string }[];
  references?: readonly ReferenceLine[];
  ariaLabel: string;
  maxWidth?: number;
}

const M = { top: 22, right: 12, bottom: 26, left: 40 };
/** Average advance of a caption character, px [D: 10 px Inter averages about 0.55 em]. */
const CAPTION_CHAR_PX = 5.5;
/** The reference labels' type, as charts.module.css .refLabel sets it: measured to place them. */
const REF_FONT: LabelFont = { px: 11, weight: 400 };

/** `text` cut with an ellipsis to fit `px` (a column's slot); the column's tooltip has it whole. */
function fitCaption(text: string, px: number): string {
  const n = Math.max(3, Math.floor(px / CAPTION_CHAR_PX));
  return text.length <= n ? text : `${text.slice(0, n - 1).trimEnd()}…`;
}

export function ColumnChart({
  columns,
  slot = 1,
  seriesLabel,
  format,
  height = 180,
  xTicks,
  references = [],
  ariaLabel,
  maxWidth = 24,
}: ColumnChartProps) {
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const [active, setActive] = useState<number | null>(null);
  const captions = columns.some((c) => c.caption);
  const bottom = M.bottom + (captions ? 14 : 0);
  const max = Math.max(1, ...columns.map((c) => c.value));
  const domain = niceDomain(0, max, 4);
  const plotW = Math.max(1, width - M.left - M.right);
  const slotW = plotW / Math.max(1, columns.length);
  const gap = xTicks ? 2 : Math.max(8, slotW * 0.4);
  const colW = Math.min(maxWidth, Math.max(1, slotW - gap));
  const xAt = (i: number) => M.left + i * slotW;
  const refWidth = useTextWidth(REF_FONT);
  const placed = references
    .map((r) => ({ r, px: Math.round(xAt(r.at)) + 0.5 }))
    .sort((a, b) => a.px - b.px);
  const spots = referenceSpots(
    placed.map((p) => ({ px: p.px, width: refWidth(p.r.label) })),
    { left: M.left, right: width - M.right },
  );
  // A second row of reference labels, where one is needed, takes its room from the plot's top.
  const plotTop = M.top + Math.max(0, ...spots.map((s) => s.row)) * REF_ROW;
  const y = linearScale(domain, [height - bottom, plotTop]);
  const ticks = niceTicks(domain[0], domain[1], 4);
  const base = y(0);

  const onKeyDown = (e: KeyboardEvent<SVGSVGElement>) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step || columns.length === 0) return;
    e.preventDefault();
    setActive((i) => ((i ?? -1) + step + columns.length) % columns.length);
  };
  const hovered = active === null ? undefined : columns[active];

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
            {ticks.map((v) => {
              const py = Math.round(y(v)) + 0.5;
              return (
                <g key={v}>
                  <line
                    x1={M.left}
                    x2={width - M.right}
                    y1={py}
                    y2={py}
                    stroke={v === 0 ? 'var(--viz-axis)' : 'var(--viz-grid)'}
                  />
                  <text
                    x={M.left - 8}
                    y={py}
                    textAnchor="end"
                    dominantBaseline="middle"
                    className={styles.tick}
                  >
                    {format(v)}
                  </text>
                </g>
              );
            })}
            {xTicks?.map((t) => (
              <text
                key={t.at}
                x={xAt(t.at)}
                y={height - bottom + 15}
                textAnchor="middle"
                className={styles.tick}
              >
                {t.label}
              </text>
            ))}
          </g>
          {columns.map((c, i) => {
            const cx = xAt(i) + (slotW - colW) / 2;
            const top = y(c.value);
            const h = Math.max(0, base - top);
            const r = Math.min(4, h, colW / 2);
            return (
              <g key={c.key} onMouseEnter={() => setActive(i)}>
                <rect
                  x={xAt(i)}
                  y={plotTop}
                  width={slotW}
                  height={height - bottom - plotTop}
                  fill={active === i ? 'var(--hover-wash)' : 'transparent'}
                />
                {h > 0 ? (
                  <path
                    d={`M${cx},${base}v${-(h - r)}a${r},${r} 0 0 1 ${r},${-r}h${colW - 2 * r}a${r},${r} 0 0 1 ${r},${r}v${h - r}z`}
                    fill={seriesColor(slot)}
                  />
                ) : null}
                {c.labelled ? (
                  <text
                    x={cx + colW / 2}
                    y={top - 6}
                    textAnchor="middle"
                    className={styles.valueLabel}
                  >
                    {format(c.value)}
                  </text>
                ) : null}
                {c.label ? (
                  <text
                    x={cx + colW / 2}
                    y={height - bottom + 15}
                    textAnchor="middle"
                    className={styles.tick}
                  >
                    {c.label}
                  </text>
                ) : null}
                {c.caption ? (
                  <text
                    x={cx + colW / 2}
                    y={height - bottom + 29}
                    textAnchor="middle"
                    className={styles.caption}
                  >
                    {fitCaption(c.caption, slotW - 4)}
                  </text>
                ) : null}
              </g>
            );
          })}
          {placed.map(({ r, px }, i) => {
            const spot = spots[i] ?? { side: 'right', row: 0 };
            const left = spot.side === 'left';
            // Row 0 sits just above the plot, each row up REF_ROW higher, its line drawn up to it.
            const rise = spot.row * REF_ROW;
            return (
              <g key={r.key} aria-hidden>
                <line
                  x1={px}
                  x2={px}
                  y1={plotTop - 4 - rise}
                  y2={base}
                  stroke="var(--ink-secondary)"
                  strokeWidth={1}
                />
                <text
                  x={left ? px - REF_PAD : px + REF_PAD}
                  y={plotTop - 8 - rise}
                  textAnchor={left ? 'end' : undefined}
                  className={styles.refLabel}
                >
                  {r.label}
                </text>
              </g>
            );
          })}
        </svg>
      ) : null}
      {hovered && active !== null ? (
        <ChartTooltip
          x={xAt(active) + slotW / 2}
          y={y(hovered.value)}
          boxWidth={width}
          title={hovered.title}
          rows={[
            {
              key: 'v',
              label: seriesLabel,
              value: format(hovered.value),
              color: seriesColor(slot),
              mark: 'dot',
            },
          ]}
        />
      ) : null}
    </div>
  );
}
