/**
 * The home run's night log, recordings/wing_night_log.json.gz (vigil-wing
 * output::log_file): per apartment what the product raised and what truly
 * happened. The site reads only its truth, to say why the night's scoring
 * calls an alert false (data/home/falseAlerts). It is the simulation's record,
 * never the product's. Fetched once, with the wing (data/home/wingStore), and
 * only as the site manifest lists it, like the apartment recordings.
 */
import { create } from 'zustand';
import type { HomeNightLog } from '@/data/contract';
import { assetUrl } from '@/data/config';
import {
  invalid,
  isObject,
  requireArray,
  requireContractVersion,
  requireNumber,
  requireObject,
  requireTimed,
} from '@/data/feeds/jsonChecks';
import { loadJsonRecording } from '@/data/feeds/loadRecording';
import { requireListed } from '@/data/feeds/siteFiles';
import { isSortedByTime } from '@/data/timeline/frameIndex';
import { HOME_RUN_ID } from './homeRun';

/** The log's site file name (the run id + "_log"). */
export const NIGHT_LOG_FILE = `${HOME_RUN_ID}_log.json.gz`;

/** Light checks: the contract version, the run, and every apartment's truth in time order. */
export function parseNightLog(data: unknown): HomeNightLog {
  if (!isObject(data)) throw invalid('the file is not a JSON object');
  requireContractVersion(data, 'Night log');
  if (typeof data.runId !== 'string') throw invalid('"runId" is missing');
  requireNumber(data, 'startClockS', '');
  requireNumber(data, 'durationS', '');
  requireArray(data, 'apartments', '').forEach((apt, i) => {
    const at = `apartments[${i}]`;
    if (!isObject(apt) || typeof apt.apartmentId !== 'string')
      throw invalid(`${at}.apartmentId is missing`);
    const truth = requireObject(apt, 'truth', `${at}.`);
    const states = requireTimed(
      requireArray(truth, 'states', `${at}.truth.`),
      `${at}.truth.states`,
    );
    if (!isSortedByTime(states)) throw invalid(`${at}.truth.states are not in time order`);
    requireTimed(
      requireArray(truth, 'referenceAlerts', `${at}.truth.`),
      `${at}.truth.referenceAlerts`,
    );
  });
  return data as unknown as HomeNightLog;
}

export interface NightLogState {
  status: 'idle' | 'loading' | 'ready' | 'error';
  error: Error | null;
  log: HomeNightLog | null;
  /** Start loading (no-op once started; a failed load is tried again). */
  load: () => void;
}

export const useNightLogStore = create<NightLogState>()((set, get) => ({
  status: 'idle',
  error: null,
  log: null,
  load: () => {
    const { status } = get();
    if (status === 'loading' || status === 'ready') return;
    set({ status: 'loading', error: null });
    requireListed(NIGHT_LOG_FILE, "The night's log")
      .then((sha) =>
        loadJsonRecording(
          assetUrl(`recordings/${NIGHT_LOG_FILE}`),
          parseNightLog,
          undefined,
          undefined,
          sha,
        ),
      )
      .then(
        (log) => set({ status: 'ready', log }),
        (cause: unknown) => {
          const error = cause instanceof Error ? cause : new Error(String(cause));
          // Loud: without the log no false alert can say why, so none is marked.
          console.error(
            `The night's log did not load, so no false alert is marked: ${error.message}`,
          );
          set({ status: 'error', error });
        },
      );
  },
}));
