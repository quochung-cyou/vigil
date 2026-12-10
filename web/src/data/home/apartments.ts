/**
 * The care home's files on the site, as vigil_wing_record writes them
 * (code/crates/vigil-wing/src/output.rs, the one place the names are made):
 *
 *   recordings/wing_night.json.gz                  the wing's overview
 *   recordings/wing_night_<apt>.json.gz            each apartment's own recording (the Twin)
 *   recordings/wing_night_<apt>_perception.json.gz its camera perception
 *   renders/stream/wing_night_<apt>/stream.json    its ceiling camera's stream
 *
 * Every apartment recording is the same run as the wing's, so a resident's
 * view of any apartment and the Care home view of the night agree by
 * construction. Which apartments exist, and whose they are, comes from the
 * wing recording (`WingRecording.apartments`), never from a list here.
 */
import { useEffect } from 'react';
import { create } from 'zustand';
import type { WingApartment, WingRecording } from '@/data/contract';
import { assetUrl, feedConfig } from '@/data/config';
import { loadRecording, type LoadLabel } from '@/data/feeds/loadRecording';
import { recordingCache, recordingKey } from '@/data/feeds/recordingCache';
import { ReplayFeed } from '@/data/feeds/ReplayFeed';
import { recordingFileNames, requireListed } from '@/data/feeds/siteFiles';
import { perceptionFile, perceptionUrlFor } from '@/data/perception/stores';
import { useFeedStore } from '@/data/store/feedStore';
import { HOME_RUN_ID } from './homeRun';

export { apartmentOf, HOME_RUN_ID } from './homeRun';

/** The apartment a resident lives in, from the wing's apartments. */
export function apartmentOfResident(wing: WingRecording, residentId: string): WingApartment | undefined {
  return wing.apartments.find((a) => a.residentId === residentId);
}

/** The resident of an apartment, from the wing's apartments. */
export function residentOfApartment(wing: WingRecording, apartmentId: string): string | undefined {
  return wing.apartments.find((a) => a.id === apartmentId)?.residentId;
}

/** Recording id of an apartment of the home run ("wing_night_apt-3"). */
export function apartmentRecordingId(apartmentId: string, runId = HOME_RUN_ID): string {
  return `${runId}_${apartmentId}`;
}

/** Site path of an apartment's recording. */
export function apartmentRecordingPath(apartmentId: string, runId = HOME_RUN_ID): string {
  return `recordings/${apartmentRecordingId(apartmentId, runId)}.json.gz`;
}

/** Stream manifest of a recording's ceiling camera. */
export function streamPathFor(recordingId: string): string {
  return `renders/stream/${recordingId}/stream.json`;
}

interface AttachedState {
  /** The recording URL the shared feed plays. */
  url: string;
  detach: (() => void) | null;
}

/** Which recording the app's feed plays (the app attaches the default at start). */
const useAttached = create<AttachedState>()(() => ({ url: feedConfig.recordingUrl, detach: null }));

/**
 * How an apartment night's load shows in the loaders: per URL, so a load left
 * running by a previous apartment never moves this one's bar, and the same
 * for a link's prefetch and the view it opens (prefetchApartment).
 */
function apartmentProgress(url: string): LoadLabel {
  return { key: `apartment-recording:${url}`, label: "The apartment's night" };
}

/**
 * Point the app's feed at `url` (no-op if it already plays it). With
 * `sha256` the file must be exactly the one a manifest or day file names
 * (a function resolves it when the feed loads; see ReplayFeedOptions).
 */
export function playRecording(
  url: string,
  options: { sha256?: string | (() => Promise<string>) } = {},
): void {
  const state = useAttached.getState();
  if (state.url === url) return;
  state.detach?.();
  // The feed attached at start-up is replaced; the store mirrors the new one.
  useFeedStore.getState().feed?.dispose();
  const detach = useFeedStore
    .getState()
    .attach(
      new ReplayFeed({
        source: url,
        expectedSha256: options.sha256,
        progress: apartmentProgress(url),
      }),
    );
  useAttached.setState({ url, detach });
}

/**
 * Play apartment `apartmentId`'s recording in the app's feed, pinned to the
 * site manifest (recordings/manifest.json): its JSON must have the sha256 the
 * manifest lists, and a copy the manifest does not list is refused.
 */
export function useApartmentFeed(apartmentId: string): void {
  useEffect(() => {
    const [name] = recordingFileNames(apartmentRecordingId(apartmentId));
    playRecording(assetUrl(apartmentRecordingPath(apartmentId)), {
      sha256: () => requireListed(name, "The apartment's recording"),
    });
  }, [apartmentId]);
}

/**
 * Start loading apartment `apartmentId`'s night (pinned to the manifest, as
 * useApartmentFeed plays it) and its perception file into the session's
 * cache, for a link's prefetch: the resident view then finds both loaded.
 * Nothing is shown from here; a failure is the view's to report when it loads.
 * Its bytes are counted under the view's own key in the background, so a view
 * opened while it is in flight shows what has arrived and what follows.
 */
export function prefetchApartment(apartmentId: string): void {
  const id = apartmentRecordingId(apartmentId);
  const url = assetUrl(apartmentRecordingPath(apartmentId));
  const [name] = recordingFileNames(id);
  void requireListed(name, "The apartment's recording")
    .then((sha) =>
      recordingCache.get(recordingKey(url, sha), () =>
        loadRecording(url, undefined, undefined, sha, {
          ...apartmentProgress(url),
          background: true,
        }),
      ),
    )
    .catch(() => {});
  void perceptionFile(perceptionUrlFor(id, true)).catch(() => {});
}
