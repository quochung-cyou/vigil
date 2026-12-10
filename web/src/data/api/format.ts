/**
 * Words for the organisation pages that exist nowhere else: resident
 * activities, alarm stages, onboarding status, contract names, and clock
 * times of API instants in the site's time zone. Everything the recordings'
 * pages also show has one module and is imported from there: person states
 * (`dashboard/ward/stateText`), event kinds and severity tones
 * (`dashboard/alarms/severity`), durations and clocks (`lib/format`).
 */
import type {
  AlarmStage,
  ApartmentStatus,
  CommandView,
  DataCategory,
  ResidentActivity,
  StaffActionKind,
} from '@/data/contract';
import { formatClock, formatDuration } from '@/lib/format';
import type { Tone } from '@/ui/status';

const ACTIVITY_WORDS: Record<ResidentActivity, string> = {
  Asleep: 'Asleep',
  AwakeInBed: 'Awake in bed',
  InBed: 'In bed',
  OnBedEdge: 'On the bed edge',
  UpInRoom: 'Up in the room',
  InBathroom: 'In the bathroom',
  OutOfRoom: 'Out of the room',
  NotObserved: 'Not observed',
  OnFloor: 'On the floor',
  NoData: 'No data',
};

export function activityWords(a: ResidentActivity): string {
  return ACTIVITY_WORDS[a];
}

export function activityTone(a: ResidentActivity): Tone {
  if (a === 'OnFloor') return 'critical';
  if (a === 'OnBedEdge' || a === 'UpInRoom' || a === 'OutOfRoom') return 'warning';
  if (a === 'Asleep' || a === 'InBed' || a === 'AwakeInBed') return 'good';
  return 'neutral';
}

const STAGE_WORDS: Record<AlarmStage, string> = {
  Raised: 'Waiting for staff',
  RobotOnWay: 'Robot on its way',
  RobotPresent: 'Robot with the resident',
  Acknowledged: 'Acknowledged',
  StaffPresent: 'Carer with the resident',
  Resolved: 'Resolved',
};

export function stageWords(s: AlarmStage): string {
  return STAGE_WORDS[s];
}

const ACTION_WORDS: Record<StaffActionKind, string> = {
  Acknowledge: 'Acknowledge',
  Arrive: "I'm here",
  Resolve: 'Resolve',
};

/**
 * A staff command the room node has not applied, in words: on its way,
 * refused (the node's reason as it gave it), or not delivered. Null once
 * applied (the alarm's stage shows it).
 */
export function commandLine(c: CommandView, now: number): string | null {
  const what = ACTION_WORDS[c.action];
  if (c.outcome === null) {
    return Date.parse(c.expiresAt) < now
      ? `${what}: sent ${formatDuration(secondsSince(c.issuedAt, now))} ago and expired; the room node has not answered yet`
      : `${what}: sent to the room node, waiting for its answer`;
  }
  if (c.outcome === 'Applied') return null;
  if ('Rejected' in c.outcome)
    return `${what} refused by the room node: ${c.outcome.Rejected.reason}`;
  return `${what} not delivered: ${c.outcome.Stale.reason}`;
}

/** A contract variant name in words: "SittingOnBedEdge" → "Sitting on bed edge". */
export function words(name: string): string {
  return name
    .replace(/([a-z])([A-Z])/g, '$1 $2')
    .replace(/ ([A-Z])/g, (m) => m.toLowerCase())
    .replace(/^./, (c) => c.toUpperCase());
}

const STATUS_WORDS: Record<ApartmentStatus, string> = {
  Setup: 'Setting up',
  Mapping: 'Robot mapping',
  Review: 'Map to review',
  Commissioning: 'Commissioning',
  Live: 'Live',
};

export function apartmentStatusWords(s: ApartmentStatus): string {
  return STATUS_WORDS[s];
}

export function apartmentStatusTone(s: ApartmentStatus): Tone {
  return s === 'Live' ? 'good' : s === 'Commissioning' || s === 'Review' ? 'warning' : 'neutral';
}

export function categoryWords(c: DataCategory): string {
  return words(c);
}

/** Seconds from the instant `at` (RFC 3339) to `now` (ms), for `formatDuration`. */
export function secondsSince(at: string, now: number): number {
  return (now - Date.parse(at)) / 1000;
}

const siteClocks = new Map<string, Intl.DateTimeFormat>();

/** Seconds after local midnight of an instant (ms) on the site's clock, for `lib/format` clocks and chart ticks. */
export function clockSecondsAt(at: number, timeZone: string): number {
  let f = siteClocks.get(timeZone);
  if (!f) {
    f = new Intl.DateTimeFormat('en-GB', {
      hour: 'numeric',
      minute: 'numeric',
      second: 'numeric',
      hourCycle: 'h23',
      timeZone,
    });
    siteClocks.set(timeZone, f);
  }
  const parts = f.formatToParts(new Date(at));
  const part = (type: Intl.DateTimeFormatPartTypes) =>
    Number(parts.find((p) => p.type === type)?.value ?? 0);
  const ms = ((at % 1000) + 1000) % 1000;
  return part('hour') * 3600 + part('minute') * 60 + part('second') + ms / 1000;
}

/** "02:14": an instant (RFC 3339) on the site's clock. */
export function clockAt(at: string, timeZone: string): string {
  return formatClock(clockSecondsAt(Date.parse(at), timeZone), false);
}
