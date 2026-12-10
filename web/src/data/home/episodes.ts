/**
 * Alarm episodes as the room nodes recorded them (vigil_care::episode, the one
 * lifecycle; docs/SITE_MAP.md, "product outputs"): the one module the site
 * reads them through, for the care home (`WingRecording.episodes`, or its
 * uplinked `episodeUpdates`), an apartment's recording (`Recording.episodes`)
 * and the day file (`ResidentDay.episodes`). Nothing here derives an episode
 * from events again:
 * - an episode is open from its `openedT` until its recorded `resolvedT` (a
 *   carer's resolve or the room node's auto-resolve), and stays open while it
 *   has none;
 * - its headline at a time is its latest raise at or before that time among
 *   the headlines the room node recorded (the node's rule: the highest
 *   severity; among equal, the latest until acknowledged), and its severity
 *   is that raise's.
 */
import type {
  AlarmEpisode,
  EpisodeRaise,
  EpisodeUpdate,
  Severity,
  WingRecording,
} from '@/data/contract';

/** An episode's key for good: its room node, that node's boot (counter and nonce), its id in the boot. */
export function episodeKey(ep: AlarmEpisode): string {
  return `${ep.source}/${ep.boot}/${ep.bootNonce}/${ep.id}`;
}

/**
 * The records as they stand after the uplinked updates, in order: the last
 * record of each episode, in the order the episodes first appear (the
 * contract's `EpisodeUpdate::replay`).
 */
export function replayUpdates(updates: readonly EpisodeUpdate[]): AlarmEpisode[] {
  const last = new Map<string, AlarmEpisode>();
  for (const u of updates) last.set(episodeKey(u.episode), u.episode);
  return [...last.values()];
}

/**
 * The home's episodes as its room nodes recorded them. A file that carries
 * only what the nodes uplinked replays it to the same records (the contract:
 * replayed in order, the updates end as `episodes`), in the order the
 * episodes opened rather than apartment by apartment.
 */
export function homeEpisodes(wing: WingRecording): readonly AlarmEpisode[] {
  return wing.episodes ?? replayUpdates(wing.episodeUpdates ?? []);
}

/** Open at t: opened at or before t and not resolved by then. */
export function isOpenAt(ep: AlarmEpisode, t: number): boolean {
  return ep.openedT <= t && (ep.resolvedT === null || t < ep.resolvedT);
}

export function openEpisodesAt(episodes: readonly AlarmEpisode[], t: number): AlarmEpisode[] {
  return episodes.filter((ep) => isOpenAt(ep, t));
}

/** The resident's open episode at t, or null (allocation-free, for render loops). */
export function openEpisodeOf(
  episodes: readonly AlarmEpisode[],
  residentId: string,
  t: number,
): AlarmEpisode | null {
  for (const ep of episodes) if (ep.residentId === residentId && isOpenAt(ep, t)) return ep;
  return null;
}

/**
 * The episode's headline as it stood at t: the latest of its recorded
 * headlines at or before t (of two at the same time, the later recorded).
 * Null before the episode opened.
 */
export function headlineAt(ep: AlarmEpisode, t: number): EpisodeRaise | null {
  let head: EpisodeRaise | null = null;
  for (const h of ep.headlines) if (h.t <= t && (head === null || h.t >= head.t)) head = h;
  return head;
}

/** The headline of the resident's open episode at t, or null when none is open (allocation-free). */
export function openHeadlineOf(
  episodes: readonly AlarmEpisode[],
  residentId: string,
  t: number,
): EpisodeRaise | null {
  const ep = openEpisodeOf(episodes, residentId, t);
  return ep ? headlineAt(ep, t) : null;
}

const SEVERITY_RANK: Record<Severity, number> = { Info: 0, Alert: 1, Alarm: 2 };

/** Time of the episode's latest recorded raise at or before t. */
function lastRaiseT(ep: AlarmEpisode, t: number): number {
  let last = ep.openedT;
  for (const r of ep.raised) if (r.t <= t && r.t > last) last = r.t;
  return last;
}

/**
 * The open episode that needs attention most at t: the highest headline
 * severity, then the most recent raise. Null when none is open.
 */
export function mostUrgentAt(episodes: readonly AlarmEpisode[], t: number): AlarmEpisode | null {
  let best: { ep: AlarmEpisode; rank: number; raisedT: number } | null = null;
  for (const ep of episodes) {
    const head = isOpenAt(ep, t) ? headlineAt(ep, t) : null;
    if (!head) continue;
    const rank = SEVERITY_RANK[head.severity];
    const raisedT = lastRaiseT(ep, t);
    if (!best || rank > best.rank || (rank === best.rank && raisedT > best.raisedT)) {
      best = { ep, rank, raisedT };
    }
  }
  return best?.ep ?? null;
}

/**
 * Seconds from the first fall a room node raised to a carer arriving at that
 * episode (its recorded `arrivedT`): null without a fall, or with no carer
 * arriving after it. `inside` limits the falls counted to a period.
 */
export function fallHelpS(
  episodes: readonly AlarmEpisode[],
  inside: (t: number) => boolean = () => true,
): number | null {
  let first: { fallT: number; arrivedT: number | null } | null = null;
  for (const ep of episodes) {
    const fall = ep.raised.find((r) => r.kind === 'Fall' && inside(r.t));
    if (fall && (!first || fall.t < first.fallT)) first = { fallT: fall.t, arrivedT: ep.arrivedT };
  }
  if (!first || first.arrivedT === null || first.arrivedT < first.fallT) return null;
  return first.arrivedT - first.fallT;
}
