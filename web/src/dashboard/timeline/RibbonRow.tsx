import type { StateSegment } from '@/data/derive/stateSegments';
import type { LinearScale } from '@/charts/scale';
import { formatDuration, formatRecordingClock } from '@/lib/format';
import { toneColor } from '@/ui/status';
import { StateIcon } from '@/dashboard/state/StateIcon';
import { stateLabel } from '@/dashboard/state/stateText';
import type { HoverHandler } from './hoverInfo';
import { ribbonRects } from './ribbon';

export interface RibbonRowProps {
  label: string;
  segments: readonly StateSegment[];
  x: LinearScale;
  y: number;
  height: number;
  labelX: number;
  startClockS: number;
  onHover: HoverHandler;
}

/** Pictograms appear inside segments at least this wide, so state never rides on colour alone. */
const ICON_MIN_WIDTH = 22;
const GLYPH_INK = '#141413';

/** One row of the state ribbon: tone-coloured segments with a 2 px surface gap. */
export function RibbonRow({
  label,
  segments,
  x,
  y,
  height,
  labelX,
  startClockS,
  onHover,
}: RibbonRowProps) {
  const rects = ribbonRects(segments, x);
  const icon = height - 4;
  return (
    <g>
      <text
        x={labelX}
        y={y + height / 2}
        dominantBaseline="middle"
        fill="var(--ink-muted)"
        fontSize={11}
      >
        {label}
      </text>
      {rects.map((r) => (
        <g
          key={`${r.segment.state}-${r.segment.start}`}
          onPointerEnter={() =>
            onHover({
              x: r.x + r.width / 2,
              y,
              title: stateLabel(r.segment.state),
              rows: [
                {
                  key: 'd',
                  label: `from ${formatRecordingClock(startClockS, r.segment.start)}`,
                  value: formatDuration(r.segment.end - r.segment.start),
                  color: toneColor(r.tone),
                  mark: 'dot',
                },
              ],
              footer: label,
            })
          }
          onPointerLeave={() => onHover(null)}
        >
          <rect x={r.x} y={y} width={r.width} height={height} rx={3} fill={toneColor(r.tone)} />
          {r.width >= ICON_MIN_WIDTH ? (
            <g
              transform={`translate(${r.x + r.width / 2 - icon / 2}, ${y + 2})`}
              pointerEvents="none"
            >
              <StateIcon state={r.segment.state} size={icon} color={GLYPH_INK} />
            </g>
          ) : null}
        </g>
      ))}
    </g>
  );
}
