import { describe, expect, it } from 'vitest';
import type { AlarmEpisode, EpisodeUpdate, Recording, WingRecording } from '@/data/contract';
import { jsonAsset } from '@/test/fixtures';
import { raise, recordedEpisode } from '@/test/episodes';
import wingNightUrl from '../../../public/recordings/wing_night.json.gz?inline';
import {
  episodeKey,
  fallHelpS,
  headlineAt,
  homeEpisodes,
  isOpenAt,
  mostUrgentAt,
  openEpisodeOf,
  openEpisodesAt,
  openHeadlineOf,
  replayUpdates,
} from './episodes';
import { parseWing } from './parseWing';

/** The apartments' recordings the site ships (the perception files are another kind). */
const APARTMENT_FILES = import.meta.glob<string>(
  '../../../public/recordings/wing_night_apt-*.json.gz',
  {
    query: '?inline',
    import: 'default',
    eager: true,
  },
);

describe('an episode is open from its opening to its recorded resolution', () => {
  const ep = recordedEpisode([raise(10, 'BedExit')], { resolvedT: 40, resolution: 'Auto' });

  it('is closed before it opened and from its resolution on', () => {
    expect([9.9, 10, 39.9, 40, 41].map((t) => isOpenAt(ep, t))).toEqual([
      false,
      true,
      true,
      false,
      false,
    ]);
  });

  it('stays open while the node has recorded no resolution', () => {
    const open = recordedEpisode([raise(10, 'Fall', 'Alarm')], { acknowledgedT: 20, arrivedT: 30 });
    expect(isOpenAt(open, 1e6)).toBe(true);
  });

  it("finds a resident's open episode at a time, and only theirs", () => {
    const later = recordedEpisode([raise(60, 'LongBathroomStay')], { id: 2 });
    const other = recordedEpisode([raise(20, 'BedExit')], { residentId: 'resident-2' });
    const all = [ep, later, other];
    expect(openEpisodeOf(all, 'resident-1', 30)).toBe(ep);
    expect(openEpisodeOf(all, 'resident-1', 50)).toBeNull();
    expect(openEpisodeOf(all, 'resident-1', 70)).toBe(later);
    expect(openEpisodeOf(all, 'nobody', 30)).toBeNull();
    expect(openEpisodesAt(all, 30)).toEqual([ep, other]);
    expect(openHeadlineOf(all, 'resident-1', 50)).toBeNull();
  });
});

describe("an episode's headline is its latest recorded headline at the time shown", () => {
  const edge = raise(10, 'SittingOnBedEdge');
  const aid = raise(10, 'AidOutOfReach');
  const exit = raise(20, 'BedExit');
  const fall = raise(30, 'Fall', 'Alarm');
  const walking = raise(45, 'WalkingWithoutAid', 'Alarm');
  // Acknowledged at 40: the node raised walking-without-aid at 45 but kept the fall as the headline.
  const ep = recordedEpisode([edge, aid, exit, fall, walking], {
    headlines: [edge, aid, exit, fall],
    acknowledgedT: 40,
  });

  it('follows the recorded headlines, with the severity of that raise', () => {
    expect(headlineAt(ep, 9)).toBeNull();
    expect(headlineAt(ep, 10)).toBe(aid);
    expect(headlineAt(ep, 25)).toBe(exit);
    expect(headlineAt(ep, 35)).toEqual({ t: 30, kind: 'Fall', severity: 'Alarm' });
    expect(openHeadlineOf([ep], 'resident-1', 25)?.severity).toBe('Alert');
  });

  it('is never re-derived from the raises: a raise the node did not make the headline is not one', () => {
    expect(headlineAt(ep, 50)).toBe(fall);
  });

  it('picks the most urgent open episode: the highest severity, then the latest raise', () => {
    const alert = recordedEpisode([raise(5, 'BedExit'), raise(50, 'LongBathroomStay')], {
      residentId: 'resident-2',
      apartmentId: 'apt-2',
    });
    expect(mostUrgentAt([ep, alert], 25)?.apartmentId).toBe('apt-1');
    expect(mostUrgentAt([ep, alert], 35)?.apartmentId).toBe('apt-1');
    const quieter = { ...ep, headlines: [edge, aid, exit], raised: [edge, aid, exit] };
    expect(mostUrgentAt([quieter, alert], 25)?.apartmentId).toBe('apt-1');
    expect(mostUrgentAt([quieter, alert], 55)?.apartmentId).toBe('apt-2');
    expect(mostUrgentAt([quieter, alert], 4)).toBeNull();
  });
});

describe('the uplinked updates and the records', () => {
  const update = (t: number, episode: AlarmEpisode): EpisodeUpdate => ({ t, episode });
  const one = recordedEpisode([raise(1, 'Fall', 'Alarm')]);
  const two = recordedEpisode([raise(2, 'BedExit')], { id: 2 });
  const oneResolved = { ...one, resolvedT: 3, resolution: 'Staff' as const };

  it('replay to the last record of each episode, in the order they first appear', () => {
    expect(replayUpdates([update(1, one), update(2, two), update(3, oneResolved)])).toEqual([
      oneResolved,
      two,
    ]);
    // The same id in another boot of the node is another episode.
    const otherBoot = { ...one, boot: 2 };
    expect(episodeKey(otherBoot)).not.toBe(episodeKey(one));
    expect(replayUpdates([update(3, oneResolved), update(4, otherBoot)])).toHaveLength(2);
  });

  it('give the home its episodes when a file carries only the updates', () => {
    const wing = { episodeUpdates: [update(1, one), update(3, oneResolved)] } as WingRecording;
    expect(homeEpisodes(wing)).toEqual([oneResolved]);
    expect(homeEpisodes({ episodes: [two] } as WingRecording)).toEqual([two]);
  });
});

describe('help after a fall', () => {
  it('is the time from the fall raise to the carer arriving at that episode', () => {
    const fell = recordedEpisode([raise(10, 'BedExit'), raise(30, 'Fall', 'Alarm')], {
      arrivedT: 75,
    });
    expect(fallHelpS([fell])).toBe(45);
    expect(fallHelpS([fell], (t) => t < 20)).toBeNull();
    expect(fallHelpS([{ ...fell, arrivedT: null }])).toBeNull();
    expect(fallHelpS([recordedEpisode([raise(5, 'BedExit')], { arrivedT: 9 })])).toBeNull();
  });
});

const wing: WingRecording = parseWing(await jsonAsset(wingNightUrl));

describe("the rehearsal night's recorded episodes", () => {
  const episodes = homeEpisodes(wing);
  const updates = wing.episodeUpdates ?? [];

  it('are the records the uplinked updates replay to', () => {
    // The file lists them apartment by apartment; the updates come in the night's time order.
    const byKey = (eps: readonly AlarmEpisode[]) =>
      [...eps].sort((a, b) => episodeKey(a).localeCompare(episodeKey(b)));
    expect(episodes.length).toBeGreaterThan(0);
    expect(updates.length).toBeGreaterThan(episodes.length);
    expect(episodes).toBe(wing.episodes);
    expect(byKey(replayUpdates(updates))).toEqual(byKey(episodes));
  });

  it('read at each update time, are open and headed exactly as the node uplinked them then', () => {
    const final = new Map(episodes.map((ep) => [episodeKey(ep), ep]));
    for (const u of updates) {
      const ep = final.get(episodeKey(u.episode)) as AlarmEpisode;
      expect(isOpenAt(ep, u.t)).toBe(u.episode.resolvedT === null);
      expect(headlineAt(ep, u.t)).toEqual(u.episode.headlines[u.episode.headlines.length - 1]);
    }
  });

  it('close when the room node resolved them, staff or auto, whatever the events say', () => {
    expect(episodes.some((ep) => ep.resolution === 'Auto')).toBe(true);
    for (const ep of episodes) {
      if (ep.resolvedT === null) continue;
      expect(openEpisodeOf(episodes, ep.residentId, ep.resolvedT)).not.toBe(ep);
      expect(openEpisodeOf(episodes, ep.residentId, (ep.openedT + ep.resolvedT) / 2)).toBe(ep);
    }
  });

  it("are each apartment recording's own episodes", async () => {
    for (const apt of wing.apartments) {
      const url = APARTMENT_FILES[`../../../public/recordings/wing_night_${apt.id}.json.gz`];
      expect(url, apt.id).toBeDefined();
      const recording = await jsonAsset<Recording>(url as string);
      expect(recording.episodes ?? [], apt.id).toEqual(
        episodes.filter((ep) => ep.apartmentId === apt.id),
      );
    }
  });
});
