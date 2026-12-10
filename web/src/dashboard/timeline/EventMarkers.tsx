import type { CareEvent } from '@/data/contract';
import type { LinearScale } from '@/charts/scale';
import { StatusIcon } from '@/ui/icons/StatusIcon';
import type { FalseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { eventMarkerHover, type HoverHandler } from './hoverInfo';
import { clusterMarkers } from './ribbon';

export interface EventMarkersProps {
  /** Events to mark (see markerEvents), ascending. */
  events: readonly CareEvent[];
  x: LinearScale;
  y: number;
  size?: number;
  startClockS: number;
  /** The night's scoring's false alerts, marked in the tooltip (simulation lens). */
  falseAlertOf: FalseAlertOf;
  onHover: HoverHandler;
  onSelect: (t: number) => void;
}

/** Shape-coded status icons at the times of raised events; nearby events merge into one marker. */
export function EventMarkers({
  events,
  x,
  y,
  size = 14,
  startClockS,
  falseAlertOf,
  onHover,
  onSelect,
}: EventMarkersProps) {
  const markers = clusterMarkers(events, x, size + 2);
  return (
    <g>
      {markers.map((m) => (
        <g
          key={`${m.t}-${m.events.length}`}
          transform={`translate(${m.x - size / 2}, ${y})`}
          style={{ cursor: 'pointer' }}
          data-false-alert={m.events.some((e) => falseAlertOf(e) !== null) || undefined}
          onClick={() => onSelect(m.t)}
          onPointerEnter={() => onHover(eventMarkerHover(m, y, startClockS, falseAlertOf))}
          onPointerLeave={() => onHover(null)}
        >
          <rect x={-5} y={-5} width={size + 10} height={size + 10} fill="transparent" />
          <StatusIcon tone={m.tone} size={size} />
        </g>
      ))}
    </g>
  );
}
