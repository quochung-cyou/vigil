/**
 * What the care home's building shows, from the recording only: the playback
 * timeline, the apartments' floor plans and the room nodes' detection scores
 * as written by the simulator's scoring. The alarm episodes are the room
 * nodes' records, read through data/home/episodes.
 */
import type { ApartmentSummary, CareEvent, DetectionScore, WingRecording } from '@/data/contract';
import type { TimelineSource } from '@/data/store/timelineStore';
import { pointInPolygon } from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';

export const WING_TIMELINE_ID = 'wing';

/** Care events of the wing (state changes are frame data, not marks). */
export function wingCareEvents(wing: WingRecording): CareEvent[] {
  return wing.events.map((e) => e.event).filter((e) => e.kind !== 'StateChanged');
}

/** The playback timeline of the wing night. */
export function wingTimeline(wing: WingRecording): TimelineSource {
  const first = wing.frames[0];
  const last = wing.frames[wing.frames.length - 1];
  return {
    id: WING_TIMELINE_ID,
    range: { start: first?.t ?? 0, end: last?.t ?? 0 },
    startClockS: wing.meta.startClockS,
    events: wingCareEvents(wing),
    recordingId: wing.meta.id,
  };
}

export interface DetectionSummary {
  detected: number;
  total: number;
  /** Median time from the true event to the room node's alert, seconds. */
  medianLatencyS: number | null;
  falseAlerts: number;
  /**
   * The detections the scoring reports as early (`DetectionScore.earlyByS`:
   * a long bathroom stay raised inside the stay, more than 5 s before its
   * reference, ledger N-61), each with how much before, s. They count as
   * detected.
   */
  early: readonly { kind: DetectionScore['kind']; byS: number }[];
}

function summarise(detection: readonly DetectionScore[], falseAlerts: number): DetectionSummary {
  const latencies = detection
    .map((d) => d.timeToDetectS)
    .filter((x): x is number => x !== null)
    .sort((a, b) => a - b);
  const mid = latencies.length / 2;
  const median =
    latencies.length === 0
      ? null
      : latencies.length % 2
        ? (latencies[Math.floor(mid)] as number)
        : ((latencies[mid - 1] as number) + (latencies[mid] as number)) / 2;
  return {
    detected: latencies.length,
    total: detection.length,
    medianLatencyS: median,
    falseAlerts,
    early: detection.flatMap((d) =>
      d.earlyByS === undefined ? [] : [{ kind: d.kind, byS: d.earlyByS }],
    ),
  };
}

export function detectionSummary(s: ApartmentSummary): DetectionSummary {
  return summarise(s.detection, s.falseAlerts);
}

/** The whole home's: every apartment's true events, with one median over all of them. */
export function homeDetection(wing: WingRecording): DetectionSummary {
  return summarise(
    wing.summaries.flatMap((s) => s.detection),
    wing.summaries.reduce((n, s) => n + s.falseAlerts, 0),
  );
}

/** Floor-plan polygons of each apartment's rooms ("apt-1/bedroom" …). */
export function apartmentPolygons(wing: WingRecording): Map<string, Vec2[][]> {
  const out = new Map<string, Vec2[][]>();
  for (const apt of wing.apartments) {
    out.set(
      apt.id,
      wing.layout.rooms.filter((r) => r.id.startsWith(`${apt.id}/`)).map((r) => r.polygon),
    );
  }
  return out;
}

/** The apartment whose rooms contain the floor point, or null (corridor, shared rooms). */
export function pickApartment(polygons: ReadonlyMap<string, Vec2[][]>, p: Vec2): string | null {
  for (const [id, rooms] of polygons) if (rooms.some((poly) => pointInPolygon(p, poly))) return id;
  return null;
}

export interface Bounds2 {
  min: Vec2;
  max: Vec2;
}

export function boundsOf(polygons: readonly (readonly Vec2[])[]): Bounds2 {
  const min: Vec2 = [Infinity, Infinity];
  const max: Vec2 = [-Infinity, -Infinity];
  for (const poly of polygons) {
    for (const [x, y] of poly) {
      min[0] = Math.min(min[0], x);
      min[1] = Math.min(min[1], y);
      max[0] = Math.max(max[0], x);
      max[1] = Math.max(max[1], y);
    }
  }
  return { min, max };
}

export type PostureSourceKind = 'camera' | 'scaffold';

/** What fed the room nodes' care engines, from meta.postureSource (truth used as scaffolding is flagged). */
export function postureSourceKind(postureSource: string): PostureSourceKind {
  return /scaffold|ground[- ]truth/i.test(postureSource) ? 'scaffold' : 'camera';
}
