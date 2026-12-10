/**
 * A person's state over the night as contiguous segments, from the
 * simulator's ground truth (frames) or from what the system detected (events).
 */
import type { CareEvent, PersonState, WorldFrame } from '@/data/contract';
import type { TimeRange } from '@/data/timeline/clock';

export interface StateSegment {
  readonly state: PersonState;
  readonly start: number;
  readonly end: number;
}

/**
 * Ground-truth segments from `PersonFrame.truthState`. Frames where the
 * person is absent end the current segment (a gap, not a state).
 */
export function truthSegments(frames: readonly WorldFrame[], personId: string): StateSegment[] {
  const segments: StateSegment[] = [];
  let open: { state: PersonState; start: number } | null = null;
  let lastSeen = 0;
  for (const frame of frames) {
    const person = frame.people.find((p) => p.id === personId);
    if (!person) {
      if (open) segments.push({ ...open, end: lastSeen });
      open = null;
      continue;
    }
    if (open && open.state !== person.truthState) {
      segments.push({ ...open, end: frame.t });
      open = null;
    }
    open ??= { state: person.truthState, start: frame.t };
    lastSeen = frame.t;
  }
  if (open) segments.push({ ...open, end: lastSeen });
  return segments.filter((s) => s.end > s.start);
}

/**
 * Detected segments from care events that carry a `state` for the resident.
 * Each state lasts until the next detected state or the end of the range;
 * time before the first detection has no segment.
 */
export function detectedSegments(
  events: readonly CareEvent[],
  residentId: string,
  range: TimeRange,
): StateSegment[] {
  const changes = events.filter(
    (e): e is CareEvent & { state: PersonState } => e.residentId === residentId && e.state !== null,
  );
  const segments: StateSegment[] = [];
  changes.forEach((event, i) => {
    const next = changes[i + 1];
    const last = segments[segments.length - 1];
    const end = next ? next.t : range.end;
    if (last && last.state === event.state) {
      segments[segments.length - 1] = { ...last, end };
    } else {
      segments.push({ state: event.state, start: event.t, end });
    }
  });
  return segments.filter((s) => s.end > s.start);
}

/** The segment containing time t, or null in a gap. */
export function segmentAt(segments: readonly StateSegment[], t: number): StateSegment | null {
  let lo = 0;
  let hi = segments.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    const s = segments[mid] as StateSegment;
    if (t < s.start) hi = mid - 1;
    else if (t > s.end) lo = mid + 1;
    else return s;
  }
  return null;
}

/** Segments truncated to end no later than t (the night "so far"). */
export function segmentsUntil(segments: readonly StateSegment[], t: number): StateSegment[] {
  const out: StateSegment[] = [];
  for (const s of segments) {
    if (s.start >= t) break;
    out.push(s.end > t ? { ...s, end: t } : s);
  }
  return out;
}

/** Total seconds spent in each state. */
export function timeInState(segments: readonly StateSegment[]): Map<PersonState, number> {
  const totals = new Map<PersonState, number>();
  for (const s of segments) totals.set(s.state, (totals.get(s.state) ?? 0) + (s.end - s.start));
  return totals;
}
