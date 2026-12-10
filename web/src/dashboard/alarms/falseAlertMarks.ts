/**
 * How a false alert reads on the alert itself, in every simulation-lens view
 * that lists alerts (the events list, the state timeline's markers, the
 * playback bar): a short mark, and the scoring's reason on hover. The
 * verdict is data/home/falseAlerts'; this module only words it. The
 * product's views (the cloud's) never use it: it is the simulation's check.
 */
import { useMemo } from 'react';
import type { CareEvent, HomeNightLog, WingRecording } from '@/data/contract';
import { falseAlerts, type FalseAlert, type FalseAlerts } from '@/data/home/falseAlerts';
import { useNightLogStore } from '@/data/home/nightLog';
import { useWingStore } from '@/data/home/wingStore';
import { formatNumber } from '@/lib/format';
import { STATE_TEXT } from '@/dashboard/state/stateText';
import { EVENT_KIND_LABEL } from './severity';

export interface FalseAlertMark {
  /** On the alert: "False alert (simulation's check): walking with aid". */
  mark: string;
  /** On hover: the scoring's verdict and the simulation's truth at the alert's time. */
  reason: string;
}

/** The mark of one listed event, or null (a true alert, or not a room-node alert). */
export type FalseAlertOf = (event: CareEvent) => FalseAlertMark | null;

const lowerFirst = (s: string) => s.charAt(0).toLowerCase() + s.slice(1);

export function falseAlertMark(f: FalseAlert): FalseAlertMark {
  const truth = STATE_TEXT[f.truthState];
  return {
    mark: `False alert (simulation's check): ${lowerFirst(truth.label)}`,
    reason:
      `The simulation's check, not the product's: the night's scoring matched no true ` +
      `'${EVENT_KIND_LABEL[f.event.kind]}' event to this alert. The simulation's truth at ` +
      `${formatNumber(f.event.t, 1)} s: ${lowerFirst(truth.sentence)}.`,
  };
}

/** The marks of recording `recordingId`'s events, from the night's verdicts. */
export function falseAlertOf(
  verdicts: FalseAlerts | null,
  recordingId: string | null,
): FalseAlertOf {
  return (event) => {
    const f = verdicts?.of(recordingId, event);
    return f ? falseAlertMark(f) : null;
  };
}

/** The night's verdicts, worked out once per loaded wing and log; a disagreement is reported once, loudly. */
let last: { wing: WingRecording; log: HomeNightLog; verdicts: FalseAlerts } | null = null;
function verdictsOf(wing: WingRecording, log: HomeNightLog): FalseAlerts {
  if (last?.wing !== wing || last.log !== log) {
    const verdicts = falseAlerts(wing, log);
    if (verdicts.problems.length) {
      console.error(
        `No false alert is marked; the read-back disagrees with the scoring: ${verdicts.problems.join('; ')}`,
      );
    }
    last = { wing, log, verdicts };
  }
  return last.verdicts;
}

/**
 * The marks of recording `recordingId`'s events from what is loaded: none
 * until both the wing and its night log are in (they load together, wherever
 * a page plays the wing: data/home/wingStore).
 */
export function loadedFalseAlertOf(
  wing: WingRecording | null,
  log: HomeNightLog | null,
  recordingId: string | null,
): FalseAlertOf {
  return falseAlertOf(wing && log ? verdictsOf(wing, log) : null, recordingId);
}

/**
 * The false-alert marks for the events of recording `recordingId`. It loads
 * nothing itself. The Physics page plays only the feed and fetches nothing
 * extra for the marks, so after a cold deep link its playback bar stays
 * unmarked; once a page that plays the wing has loaded it, the bar is marked
 * as everywhere else.
 */
export function useFalseAlertOf(recordingId: string | null): FalseAlertOf {
  const wing = useWingStore((s) => s.wing);
  const log = useNightLogStore((s) => s.log);
  return useMemo(() => loadedFalseAlertOf(wing, log, recordingId), [wing, log, recordingId]);
}
