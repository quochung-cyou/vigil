/**
 * The posture confusion matrix as a heatmap: rows the true posture, columns
 * the predicted one (then "missed": no person found). Each cell's shade is
 * its share of the row (one blue ramp, dark = none, light = all, the dark
 * mode anchor); the count is printed in cells that hold any frames and are
 * wide enough for it (on a phone's width a cell is too narrow for three
 * digits: a cell's bubble, or the table view, gives every count), in near-black or
 * white by the cell's lightness. Hover names the pair.
 */
import { useMemo, useState } from 'react';
import { ChartTooltip } from '@/charts/ChartTooltip';
import { formatPercent } from '@/lib/format';
import { useElementSize } from '@/ui/hooks/useElementSize';
import { useTextWidth, type LabelFont } from '@/ui/hooks/useTextWidth';
import {
  LIGHT_FROM,
  postureShort,
  rampIndex,
  RAMP_STEPS,
  type ConfusionView,
} from './perceptionView';
import styles from './charts.module.css';

const ramp = (k: number) => `var(--seq-${k})`;

const LABEL_W = 108;
const HEADER_H = 74;
/** The counts' type: set on their text, and the width a count is measured at. */
const COUNT_FONT: LabelFont = { px: 11, weight: 600 };

export function ConfusionMatrix({ view, ariaLabel }: { view: ConfusionView; ariaLabel: string }) {
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const [active, setActive] = useState<{ r: number; c: number } | null>(null);
  const textWidth = useTextWidth(COUNT_FONT);
  // Tabular figures: every digit as wide as the widest.
  const digit = useMemo(
    () => Math.max(...'0123456789'.split('').map((d) => textWidth(d))),
    [textWidth],
  );
  const cols = view.columns.length;
  const cell = Math.max(18, Math.min(52, (width - LABEL_W - 8) / cols));
  // A count inside its drawn cell (the rect, 1 px in from the cell on each side).
  const holds = (count: number) => String(count).length * digit <= cell - 2;
  const height = HEADER_H + view.rows.length * cell + 4;
  const hovered = active ? view.cells[active.r]?.[active.c] : undefined;
  return (
    <div ref={ref} className={styles.chart} style={{ height }}>
      {width > 0 ? (
        <svg
          className={styles.svg}
          width={width}
          height={height}
          role="img"
          aria-label={ariaLabel}
          onMouseLeave={() => setActive(null)}
        >
          <g aria-hidden>
            {view.columns.map((c, j) => {
              const cx = LABEL_W + j * cell + cell / 2;
              return (
                <text
                  key={c}
                  transform={`translate(${cx},${HEADER_H - 8}) rotate(-45)`}
                  className={styles.tick}
                >
                  {postureShort(c)}
                </text>
              );
            })}
            {view.rows.map((r, i) => (
              <text
                key={r}
                x={LABEL_W - 8}
                y={HEADER_H + i * cell + cell / 2}
                textAnchor="end"
                dominantBaseline="middle"
                className={styles.rowLabel}
              >
                {postureShort(r)}
              </text>
            ))}
          </g>
          {view.cells.map((row, i) =>
            row.map((c, j) => {
              const k = rampIndex(c.share);
              const x = LABEL_W + j * cell;
              const y = HEADER_H + i * cell;
              const on = active?.r === i && active.c === j;
              return (
                <g key={`${i}-${j}`} onMouseEnter={() => setActive({ r: i, c: j })}>
                  <rect
                    x={x + 1}
                    y={y + 1}
                    width={cell - 2}
                    height={cell - 2}
                    rx={4}
                    fill={c.count > 0 ? ramp(k) : 'var(--surface-sunken)'}
                    stroke={on ? 'var(--ink-primary)' : 'none'}
                    strokeWidth={on ? 1.5 : 0}
                  />
                  {c.count > 0 && holds(c.count) ? (
                    <text
                      x={x + cell / 2}
                      y={y + cell / 2}
                      textAnchor="middle"
                      dominantBaseline="middle"
                      fontSize={COUNT_FONT.px}
                      fontWeight={COUNT_FONT.weight}
                      className={styles.cellLabel}
                      fill={k >= LIGHT_FROM ? 'var(--ink-on-accent)' : 'var(--ink-primary)'}
                    >
                      {c.count}
                    </text>
                  ) : null}
                </g>
              );
            }),
          )}
        </svg>
      ) : null}
      {hovered && active ? (
        <ChartTooltip
          x={LABEL_W + active.c * cell + cell}
          y={HEADER_H + active.r * cell}
          boxWidth={width}
          title={`True ${postureShort(hovered.truth)} → ${postureShort(hovered.predicted)}`}
          rows={[
            {
              key: 'n',
              label: `of ${view.totals[active.r] ?? 0} frames`,
              value: `${hovered.count}`,
              color: ramp(rampIndex(hovered.share)),
              mark: 'dot',
            },
            {
              key: 's',
              label: 'of the true posture',
              value: formatPercent(hovered.share, 1),
              color: ramp(rampIndex(hovered.share)),
              mark: 'dot',
            },
          ]}
        />
      ) : null}
    </div>
  );
}

/** Ramp swatches for the legend (none → all of the row). */
export function RampKey() {
  return (
    <span className={styles.rampKey}>
      <span>0%</span>
      <span className={styles.ramp} aria-hidden>
        {Array.from({ length: RAMP_STEPS }, (_, k) => (
          <span key={k} style={{ background: ramp(k) }} />
        ))}
      </span>
      <span>100% of the true posture</span>
    </span>
  );
}
