import { useState, type PointerEvent } from 'react';
import type { CareEvent } from '@/data/contract';
import type { StateSegment } from '@/data/derive/stateSegments';
import { XAxis } from '@/charts/Axes';
import { ChartTooltip } from '@/charts/ChartTooltip';
import { linearScale } from '@/charts/scale';
import { clockTicks } from '@/charts/timeTicks';
import type { TimeRange } from '@/data/timeline/clock';
import { useElementSize } from '@/ui/hooks/useElementSize';
import type { FalseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { EventMarkers } from './EventMarkers';
import type { HoverInfo } from './hoverInfo';
import { RibbonRow } from './RibbonRow';
import styles from './StateTimeline.module.css';

export interface TimelineRow {
  id: string;
  label: string;
  segments: readonly StateSegment[];
}

export interface TimelinePlotProps {
  rows: readonly TimelineRow[];
  markers: readonly CareEvent[];
  /** The night's scoring's false alerts among the markers. */
  falseAlertOf: FalseAlertOf;
  range: TimeRange;
  startClockS: number;
  now: number | null;
  onSeek: (t: number) => void;
}

const LABEL_W = 62;
const RIGHT = 8;
const MARKER_Y = 2;
const ROW_Y0 = 26;
const ROW_H = 18;
const ROW_GAP = 8;

/** The SVG body of the state timeline: marker row, ribbons, clock axis, playhead. */
export function TimelinePlot({
  rows,
  markers,
  falseAlertOf,
  range,
  startClockS,
  now,
  onSeek,
}: TimelinePlotProps) {
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const [hover, setHover] = useState<HoverInfo | null>(null);
  const x = linearScale([range.start, range.end], [LABEL_W, Math.max(LABEL_W + 1, width - RIGHT)]);
  const ribbonBottom = ROW_Y0 + rows.length * (ROW_H + ROW_GAP) - ROW_GAP;
  const axisY = ribbonBottom + 8;
  const height = axisY + 24;
  const plotW = Math.max(0, width - RIGHT - LABEL_W);

  /** A click on the ribbons seeks to that time (the marker row seeks to its marker). */
  const seekAt = (event: PointerEvent<SVGSVGElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const px = event.clientX - box.left;
    const py = event.clientY - box.top;
    if (px < LABEL_W || py < ROW_Y0 - 4 || py > ribbonBottom + 4) return;
    onSeek(x.invert(px));
  };

  return (
    <div ref={ref} className={styles.plot} style={{ height }}>
      {width > 0 ? (
        <svg
          width={width}
          height={height}
          className={styles.svg}
          role="img"
          aria-label="State timeline"
          onPointerUp={seekAt}
        >
          {rows.map((row, i) => (
            <RibbonRow
              key={row.id}
              label={row.label}
              segments={row.segments}
              x={x}
              y={ROW_Y0 + i * (ROW_H + ROW_GAP)}
              height={ROW_H}
              labelX={0}
              startClockS={startClockS}
              onHover={setHover}
            />
          ))}
          <EventMarkers
            events={markers}
            x={x}
            y={MARKER_Y}
            startClockS={startClockS}
            falseAlertOf={falseAlertOf}
            onHover={setHover}
            onSelect={onSeek}
          />
          <XAxis
            ticks={clockTicks(
              [range.start, range.end],
              startClockS,
              Math.max(2, Math.floor(plotW / 80)),
            )}
            x={x}
            y0={axisY}
            x0={LABEL_W}
            x1={LABEL_W + plotW}
          />
          {now !== null ? (
            <line
              x1={x(now)}
              x2={x(now)}
              y1={ROW_Y0 - 6}
              y2={axisY}
              stroke="var(--ink-primary)"
              strokeOpacity={0.55}
              strokeWidth={1}
              pointerEvents="none"
            />
          ) : null}
        </svg>
      ) : null}
      {hover ? (
        <ChartTooltip
          x={hover.x}
          y={hover.above ? hover.y - 4 : hover.y + ROW_H + 6}
          boxWidth={width}
          title={hover.title}
          rows={hover.rows}
          footer={hover.footer}
          above={hover.above}
        />
      ) : null}
    </div>
  );
}
