/**
 * Alarm episode records for tests, in the room node's shape
 * (vigil_care::episode, `AlarmEpisode`): the tests write the record a node
 * would have written, and the site's readers (data/home/episodes) read it.
 */
import type { AlarmEpisode, EpisodeRaise, EventKind, Severity } from '@/data/contract';

export function raise(t: number, kind: EventKind, severity: Severity = 'Alert'): EpisodeRaise {
  return { t, kind, severity };
}

/**
 * An episode of resident-1 in apt-1, opened by its first raise and open
 * (nothing acknowledged, arrived or resolved) unless `over` says otherwise.
 * Its headlines are its raises unless given.
 */
export function recordedEpisode(
  raised: readonly EpisodeRaise[],
  over: Partial<AlarmEpisode> = {},
): AlarmEpisode {
  const first = raised[0];
  if (!first) throw new Error('an episode opens with a raise');
  return {
    id: 1,
    boot: 1,
    bootNonce: '00000000000000a1',
    apartmentId: 'apt-1',
    residentId: 'resident-1',
    source: 'ceiling-node-1',
    openedT: first.t,
    raised: [...raised],
    headlines: [...raised],
    acknowledgedT: null,
    acknowledgedBy: null,
    arrivedT: null,
    arrivedBy: null,
    escalatedT: null,
    resolvedT: null,
    resolvedBy: null,
    resolution: null,
    responses: [],
    refused: [],
    postFall: null,
    appliedCommands: [],
    ...over,
  };
}
