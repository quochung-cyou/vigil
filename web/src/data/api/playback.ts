/**
 * The product's outputs as they stood at one instant, read from the API
 * shapes with no rules of their own: an alarm is its last recorded change
 * (`AlarmView.changes`, computed by the cloud's episode rule), a resident's
 * state is the room node's last reported state, breathing is the estimates
 * sent so far.
 *
 * For the Demo, playback time t (seconds into the replayed night) is the
 * instant `nightStart + t` of its snapshot manifest, the convention the
 * cloud's replay uses (demo.rs `night_start`), so the 3D simulation lens and
 * the product cards share one timeline.
 */
import type {
  AlarmChange,
  AlarmView,
  BreathingPoint,
  EventView,
  PersonState,
} from '@/data/contract';

/** Playback time t of the Demo night → instant (ms since the epoch). */
export function demoInstant(nightStart: string, t: number): number {
  return Date.parse(nightStart) + t * 1000;
}

/** An instant of the Demo night → playback time t (s). */
export function demoPlaybackT(nightStart: string, at: string): number {
  return (Date.parse(at) - Date.parse(nightStart)) / 1000;
}

/** The alarm as it stood at `at` (ms): its last change by then; null before it was raised. */
export function alarmAt(alarm: AlarmView, at: number): AlarmChange | null {
  let last: AlarmChange | null = null;
  for (const c of alarm.changes) {
    if (Date.parse(c.at) > at) break;
    last = c;
  }
  return last;
}

export interface AlarmNow {
  alarm: AlarmView;
  now: AlarmChange;
}

/** Alarms raised by `at` with where each stood then, latest raised first. */
export function alarmsAt(alarms: readonly AlarmView[], at: number): AlarmNow[] {
  return alarms
    .flatMap((alarm) => {
      const now = alarmAt(alarm, at);
      return now ? [{ alarm, now }] : [];
    })
    .sort((a, b) => Date.parse(b.alarm.raisedAt) - Date.parse(a.alarm.raisedAt));
}

/** Whether an alarm still needs staff at that point. */
export function isOpen(a: AlarmNow): boolean {
  return a.now.stage !== 'Resolved';
}

export interface StateAt {
  state: PersonState;
  /** When the room node reported it (RFC 3339). */
  at: string;
}

/** The room node's last reported state at or before `at` (ms). */
export function stateAt(events: readonly EventView[], at: number): StateAt | null {
  let best: StateAt | null = null;
  let bestMs = -Infinity;
  for (const e of events) {
    if (e.state === null) continue;
    const ms = Date.parse(e.at);
    if (ms <= at && ms >= bestMs) {
      best = { state: e.state, at: e.at };
      bestMs = ms;
    }
  }
  return best;
}

/** Breathing estimates sent by `at` (ms), in time order. */
export function breathingUntil(points: readonly BreathingPoint[], at: number): BreathingPoint[] {
  return points.filter((p) => Date.parse(p.at) <= at);
}
