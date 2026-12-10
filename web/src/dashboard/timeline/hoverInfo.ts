import type { TooltipRow } from '@/charts/ChartTooltip';
import { formatRecordingClock } from '@/lib/format';
import { toneColor } from '@/ui/status';
import { shownMessage } from '@/dashboard/alarms/eventMessage';
import type { FalseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { EVENT_KIND_LABEL, eventTone, sourceLabel } from '@/dashboard/alarms/severity';
import type { EventMarker } from './ribbon';

/** What the timeline tooltip shows, anchored at a pixel position inside the plot. */
export interface HoverInfo {
  x: number;
  y: number;
  title: string;
  rows: TooltipRow[];
  footer?: string;
  /**
   * Open upward from the anchor: the event markers sit at the plot's top, and their tooltip
   * (messages, a false alert's reason) is taller than the rows below them.
   */
  above?: boolean;
}

export type HoverHandler = (info: HoverInfo | null) => void;

/**
 * An event marker's tooltip: each event's source and kind, a false alert
 * marked on its row, and the messages with any false alert's reason below.
 */
export function eventMarkerHover(
  m: EventMarker,
  y: number,
  startClockS: number,
  falseAlertOf: FalseAlertOf,
): HoverInfo {
  const marks = m.events.map(falseAlertOf);
  return {
    x: m.x,
    y,
    title: formatRecordingClock(startClockS, m.t),
    rows: m.events.map((e, i) => {
      const f = marks[i];
      return {
        key: `${e.kind}-${i}`,
        label: sourceLabel(e.source),
        value: f ? `${EVENT_KIND_LABEL[e.kind]} · ${f.mark}` : EVENT_KIND_LABEL[e.kind],
        color: toneColor(eventTone(e)),
        mark: 'dot' as const,
      };
    }),
    footer: [
      ...m.events.map((e) => shownMessage(e.message)),
      ...marks.flatMap((f) => (f ? [f.reason] : [])),
    ].join(' · '),
    above: true,
  };
}
