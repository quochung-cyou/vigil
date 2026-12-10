import { useState, type KeyboardEvent } from 'react';
import { XAxis, YGrid } from './Axes';
import { ChartTooltip } from './ChartTooltip';
import { Marker } from './LineMarks';
import { extent, linearScale, niceDomain, niceTicks, type Domain } from './scale';
import { seriesColor, type SeriesSlot } from './series';
import { useElementSize } from '@/ui/hooks/useElementSize';
import styles from './LineChart.module.css';

export interface ScatterPoint {
  key: string;
  x: number;
  y: number;
  /** Tooltip title for this mark. */
  title: string;
  /** Extra tooltip line. */
  detail?: string;
}

export interface ScatterSeries {
  id: string;
  label: string;
  slot: SeriesSlot;
  points: readonly ScatterPoint[];
}

export interface ScatterChartProps {
  series: readonly ScatterSeries[];
  height?: number;
  xLabel: string;
  formatX: (x: number) => string;
  formatY: (y: number) => string;
  xDomain?: Domain;
  yDomain?: Domain;
  ariaLabel: string;
}

const M = { top: 10, right: 16, bottom: 30, left: 44 };
/** Transparent hit radius around each 8 px marker (≥ 24 px target). */
const HIT_R = 13;

export function ScatterChart(props: ScatterChartProps) {
  const { series, height = 220 } = props;
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const [active, setActive] = useState<{ s: number; p: number } | null>(null);
  const all = series.flatMap((s) => s.points);
  const xe = extent(all.map((p) => p.x)) ?? [0, 1];
  const ye = extent(all.map((p) => p.y)) ?? [0, 1];
  const xDomain = props.xDomain ?? niceDomain(xe[0], xe[1], 5, 0.05);
  const yDomain = props.yDomain ?? niceDomain(ye[0], ye[1], 4, 0.08);
  const x = linearScale(xDomain, [M.left, Math.max(M.left + 1, width - M.right)]);
  const y = linearScale(yDomain, [height - M.bottom, M.top]);
  const flat = series.flatMap((s, si) => s.points.map((_, pi) => ({ s: si, p: pi })));

  const onKeyDown = (event: KeyboardEvent<SVGSVGElement>) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!step || flat.length === 0) return;
    event.preventDefault();
    const i = active ? flat.findIndex((f) => f.s === active.s && f.p === active.p) : -1;
    setActive(flat[(i + step + flat.length) % flat.length] ?? null);
  };

  const hovered = active ? series[active.s]?.points[active.p] : undefined;
  const hoveredSeries = active ? series[active.s] : undefined;
  const xTicks = niceTicks(xDomain[0], xDomain[1], 5).map((v) => ({
    value: v,
    label: props.formatX(v),
  }));

  return (
    <div ref={ref} className={styles.chart} style={{ height }}>
      {width > 0 ? (
        <svg
          width={width}
          height={height}
          role="img"
          aria-label={props.ariaLabel}
          tabIndex={0}
          onKeyDown={onKeyDown}
          onBlur={() => setActive(null)}
          className={styles.svg}
        >
          <YGrid
            ticks={niceTicks(yDomain[0], yDomain[1], 4)}
            y={y}
            x0={M.left}
            x1={width - M.right}
            format={props.formatY}
          />
          <XAxis ticks={xTicks} x={x} y0={height - M.bottom} x0={M.left} x1={width - M.right} />
          <text
            x={width - M.right}
            y={height - 2}
            textAnchor="end"
            fill="var(--ink-muted)"
            fontSize={11}
          >
            {props.xLabel}
          </text>
          {series.map((s, si) =>
            s.points.map((p, pi) => {
              const isActive = active?.s === si && active.p === pi;
              return (
                <g
                  key={p.key}
                  onPointerEnter={() => setActive({ s: si, p: pi })}
                  onPointerLeave={() => setActive(null)}
                >
                  <circle cx={x(p.x)} cy={y(p.y)} r={HIT_R} fill="transparent" />
                  <Marker
                    cx={x(p.x)}
                    cy={y(p.y)}
                    color={seriesColor(s.slot)}
                    r={isActive ? 5.5 : 4}
                  />
                </g>
              );
            }),
          )}
        </svg>
      ) : null}
      {hovered && hoveredSeries ? (
        <ChartTooltip
          x={x(hovered.x)}
          y={y(hovered.y)}
          boxWidth={width}
          title={hovered.title}
          rows={[
            {
              key: 'y',
              label: hoveredSeries.label,
              value: props.formatY(hovered.y),
              color: seriesColor(hoveredSeries.slot),
              mark: 'dot',
            },
          ]}
          footer={hovered.detail}
        />
      ) : null}
    </div>
  );
}
