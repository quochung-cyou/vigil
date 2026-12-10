/**
 * Which room-node alerts of the home run the night's scoring found false,
 * alert by alert: the one place the site decides it (the simulation lens).
 *
 * vigil-wing's scoring (scoring::score) publishes per apartment the true
 * events, each with the time of the room-node alert that detected it
 * (`DetectionScore.detectedT`), and how many room-node alerts matched none
 * (`ApartmentSummary.falseAlerts`, the Ward's "false alerts"). It publishes
 * no list of the false ones, so this reads it back. A room-node alert (the
 * scoring's own filter: from the apartment's room node, not Info, not a
 * state change) is true when a detected true event of its kind names its
 * time, one tick read from two clocks (data/timeline/ticks), and false
 * otherwise. Every apartment's false count must come out as the scoring's,
 * and the night log must be the scoring's run. If anything disagrees,
 * nothing is marked and `problems` says why: a verdict is never guessed.
 * Why an alert is false is the simulation's truth at its time, from the
 * night log. The product never reads any of this.
 *
 * A stopgap: it is a second copy of the scoring's logic in the web. In
 * regen-2, vigil-wing's Rust scoring publishes per-alert verdicts in the
 * apartment recording, and this read-back is deleted.
 */
import type {
  CareEvent,
  HomeNightLog,
  PersonState,
  StateChange,
  WingApartment,
  WingRecording,
} from '@/data/contract';
import { crossClockSlackS } from '@/data/timeline/ticks';
import { apartmentOf } from './homeRun';

/** One alert the scoring found false, with the simulation's truth at its time. */
export interface FalseAlert {
  apartmentId: string;
  /** The alert as the care home's recording holds it. */
  event: CareEvent;
  /** The resident's true state when the alert was raised. */
  truthState: PersonState;
}

export interface FalseAlerts {
  /** The run the verdicts are of (`WingMeta.id`). */
  runId: string;
  /** Every false alert of the night, in time order; empty when there are problems. */
  alerts: readonly FalseAlert[];
  /** Why nothing is marked: where this read-back disagrees with the published scoring. */
  problems: readonly string[];
  /**
   * The false alert an event of recording `recordingId` is (the wing's, or
   * one of its apartments'), or null: a true alert, not a room-node alert,
   * another run's recording, or a night with problems.
   */
  of: (recordingId: string | null, event: CareEvent) => FalseAlert | null;
}

/** Two readings of one tick (a file's rounded time and the scoring's float). */
function sameTick(a: number, b: number): boolean {
  return Math.abs(a - b) <= crossClockSlackS(Math.max(Math.abs(a), Math.abs(b)));
}

/** A room-node alert as the scoring counts one: from the apartment's room node, not Info, not a state change. */
export function isRoomNodeAlert(event: CareEvent, apartment: WingApartment): boolean {
  return (
    event.source === apartment.ceilingNodeId &&
    event.severity !== 'Info' &&
    event.kind !== 'StateChanged'
  );
}

/** The true state at t: the last change at or before it, or null before the first. */
function truthAt(states: readonly StateChange[], t: number): PersonState | null {
  let state: PersonState | null = null;
  for (const s of states) {
    if (s.t > t + crossClockSlackS(t)) break;
    state = s.state;
  }
  return state;
}

/** One apartment's room-node alerts, each true or false, by the scoring's detections. */
function scoreApartment(
  wing: WingRecording,
  apartment: WingApartment,
  problems: string[],
): { event: CareEvent; isFalse: boolean }[] {
  const id = apartment.id;
  const alerts = wing.events
    .filter((e) => e.apartmentId === id && isRoomNodeAlert(e.event, apartment))
    .map((e) => e.event);
  const summary = wing.summaries.find((s) => s.apartmentId === id);
  if (!summary) {
    problems.push(`${id} has no scoring summary`);
    return [];
  }
  const used = alerts.map(() => false);
  for (const d of summary.detection) {
    if (d.detectedT === null) continue;
    const at = d.detectedT;
    const i = alerts.findIndex((e, k) => !used[k] && e.kind === d.kind && sameTick(e.t, at));
    if (i < 0)
      problems.push(
        `${id}: the scoring detected ${d.kind} at ${at} s, but no room-node alert is there`,
      );
    else used[i] = true;
  }
  const scored = alerts.map((event, i) => ({ event, isFalse: !used[i] }));
  const falseCount = scored.filter((a) => a.isFalse).length;
  if (falseCount !== summary.falseAlerts) {
    problems.push(
      `${id}: ${falseCount} room-node alerts match no detected true event, the scoring counts ${summary.falseAlerts} false`,
    );
  }
  scored.forEach((a, i) => {
    for (const b of scored.slice(i + 1)) {
      if (
        a.event.kind === b.event.kind &&
        sameTick(a.event.t, b.event.t) &&
        a.isFalse !== b.isFalse
      ) {
        problems.push(
          `${id}: two ${a.event.kind} alerts at ${a.event.t} s, one true and one false, cannot be told apart`,
        );
      }
    }
  });
  return scored;
}

/** The night's false alerts, from the wing's scoring and the night log's truth. */
export function falseAlerts(wing: WingRecording, log: HomeNightLog): FalseAlerts {
  const problems: string[] = [];
  const runId = wing.meta.id;
  if (
    log.runId !== runId ||
    log.startClockS !== wing.meta.startClockS ||
    log.durationS !== wing.meta.durationS
  ) {
    problems.push(`the night log (${log.runId}) is not the care home recording's run (${runId})`);
  }
  const found: FalseAlert[] = [];
  for (const apartment of wing.apartments) {
    const scored = scoreApartment(wing, apartment, problems);
    const truth = log.apartments.find((a) => a.apartmentId === apartment.id)?.truth;
    const detection = wing.summaries.find((s) => s.apartmentId === apartment.id)?.detection ?? [];
    // The log's reference alerts are the scoring's true events, if it is the same run.
    const sameRun =
      truth !== undefined &&
      truth.referenceAlerts.length === detection.length &&
      truth.referenceAlerts.every((r, i) => {
        const d = detection[i];
        return d !== undefined && r.kind === d.kind && sameTick(r.t, d.trueT);
      });
    if (!sameRun) {
      problems.push(`${apartment.id}: the night log's true events are not the scoring's`);
      continue;
    }
    for (const { event, isFalse } of scored) {
      if (!isFalse) continue;
      const truthState = truthAt(truth.states, event.t);
      if (truthState === null) problems.push(`${apartment.id}: no true state at ${event.t} s`);
      else found.push({ apartmentId: apartment.id, event, truthState });
    }
  }
  const alerts = problems.length ? [] : found.sort((a, b) => a.event.t - b.event.t);
  return {
    runId,
    alerts,
    problems,
    of: (recordingId, event) => {
      // The wing's recording holds every apartment's alerts; an apartment's, only its own.
      const apartmentId = recordingId === runId ? null : apartmentOf(wing, recordingId)?.id;
      if (apartmentId === undefined) return null;
      return (
        alerts.find(
          (a) =>
            (apartmentId === null || a.apartmentId === apartmentId) &&
            a.event.source === event.source &&
            a.event.kind === event.kind &&
            sameTick(a.event.t, event.t),
        ) ?? null
      );
    },
  };
}
