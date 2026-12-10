/**
 * Layout for the state ribbon and its event markers: pure pixel geometry so
 * the SVG components stay declarative and the spacing rules are testable.
 */
import type { CareEvent } from '@/data/contract';
import type { StateSegment } from '@/data/derive/stateSegments';
import { toneRank, worstTone, type Tone } from '@/ui/status';
import { eventTone } from '@/dashboard/alarms/severity';
import { stateTone } from '@/dashboard/state/stateText';

export interface RibbonRect {
  segment: StateSegment;
  x: number;
  width: number;
  tone: Tone;
}

/** Segments as rectangles with a surface gap of `gapPx` between neighbours (min 1 px wide). */
export function ribbonRects(
  segments: readonly StateSegment[],
  x: (t: number) => number,
  gapPx = 2,
): RibbonRect[] {
  return segments.map((segment) => {
    const x0 = x(segment.start);
    const x1 = x(segment.end);
    const width = Math.max(1, x1 - x0 - gapPx);
    return {
      segment,
      x: x0 + Math.min(gapPx / 2, (x1 - x0) / 2),
      width,
      tone: stateTone(segment.state),
    };
  });
}

/** Distinct tones present, most severe first (for the ribbon legend). */
export function tonesPresent(segments: readonly StateSegment[]): Tone[] {
  const tones = new Set(segments.map((s) => stateTone(s.state)));
  return [...tones].sort((a, b) => toneRank(b) - toneRank(a));
}

export interface EventMarker {
  t: number;
  x: number;
  tone: Tone;
  events: CareEvent[];
}

/** Raised risks and resolutions; state changes and routine responses stay off the marker row. */
export function markerEvents(events: readonly CareEvent[], residentId: string): CareEvent[] {
  return events.filter(
    (e) =>
      e.residentId === residentId &&
      e.kind !== 'StateChanged' &&
      (e.severity !== 'Info' || e.kind === 'Resolved' || e.kind === 'StaffArrived'),
  );
}

/** Merge markers closer than `minPx` into one, keeping the worst tone. Events ascending. */
export function clusterMarkers(
  events: readonly CareEvent[],
  x: (t: number) => number,
  minPx = 14,
): EventMarker[] {
  const out: EventMarker[] = [];
  for (const e of events) {
    const px = x(e.t);
    const last = out[out.length - 1];
    if (last && px - last.x < minPx) {
      last.events.push(e);
      last.tone = worstTone([last.tone, eventTone(e)]);
    } else {
      out.push({ t: e.t, x: px, tone: eventTone(e), events: [e] });
    }
  }
  return out;
}
