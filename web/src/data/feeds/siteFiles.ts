/**
 * The site's recordings manifest, `recordings/manifest.json`. vigil-wing's
 * `output::update_manifest` writes it, one vigil-contract `SiteFileEntry`
 * per file the folder serves, keyed by file name.
 *
 * Every sha256 there is of the file's JSON content, however it is stored. A
 * reduced site copy (an apartment recording's keyframes) also names the
 * sha256 of the run's full JSON it was made from: `sourceSha256`.
 *
 * Files made from a run's recording (the robot's streams, the depth clouds)
 * record that full JSON's sha256. A reader proves they belong to the
 * recording on screen against this manifest, never by hashing the bytes it
 * fetched: those are gzip, and of the reduced copy.
 */
import type { SiteFileEntry } from '@/data/contract';
import { assetUrl } from '@/data/config';
import { jsonBody } from './jsonBody';
import { isObject } from './jsonChecks';

export const SITE_MANIFEST_PATH = 'recordings/manifest.json';

export type SiteFiles = ReadonlyMap<string, SiteFileEntry>;

type FetchLike = (input: string) => Promise<Response>;

const SHA256 = /^[0-9a-f]{64}$/;

function fail(why: string): never {
  throw new Error(`${SITE_MANIFEST_PATH}: ${why}`);
}

/** The manifest's entries by file name; throws with the reason on a malformed manifest. */
export function parseSiteFiles(data: unknown): Map<string, SiteFileEntry> {
  if (!isObject(data) || !isObject(data.files)) fail('no files object');
  const out = new Map<string, SiteFileEntry>();
  for (const [name, entry] of Object.entries(data.files)) {
    if (!isObject(entry)) fail(`${name}: not an object`);
    if (typeof entry.sha256 !== 'string' || !SHA256.test(entry.sha256))
      fail(`${name}: sha256 is not a hex sha256`);
    if (
      entry.sourceSha256 !== undefined &&
      (typeof entry.sourceSha256 !== 'string' || !SHA256.test(entry.sourceSha256))
    )
      fail(`${name}: sourceSha256 is not a hex sha256`);
    out.set(name, entry as unknown as SiteFileEntry);
  }
  return out;
}

/**
 * Fetch and parse the manifest. A missing manifest (404, or the SPA's HTML
 * page) is an empty one: no file on the site is then provably from any run.
 */
export async function fetchSiteFiles(fetchImpl: FetchLike = (u) => fetch(u)): Promise<SiteFiles> {
  const response = await fetchImpl(assetUrl(SITE_MANIFEST_PATH));
  const html = (response.headers.get('content-type') ?? '').includes('text/html');
  if (response.status === 404 || html) return new Map();
  if (!response.ok) fail(`HTTP ${response.status}`);
  return parseSiteFiles(await jsonBody(response));
}

let loaded: Promise<SiteFiles> | null = null;

/** The site's manifest, fetched once per page (a failed fetch is retried on the next call). */
export function siteFiles(): Promise<SiteFiles> {
  if (!loaded) {
    loaded = fetchSiteFiles();
    loaded.catch(() => {
      loaded = null;
    });
  }
  return loaded;
}

/** The manifest's entry for file `name` (e.g. "wing_night_apt-1.json.gz"), or null. */
export async function siteFile(name: string): Promise<SiteFileEntry | null> {
  return (await siteFiles()).get(name) ?? null;
}

/** sha256 of the run's full JSON that `entry` is, or was reduced from. */
export function entrySourceSha256(entry: SiteFileEntry): string {
  return entry.sourceSha256 ?? entry.sha256;
}

/** sha256 of the run's full JSON that site file `name` is, or was reduced from; null if not listed. */
export async function sourceSha256(name: string): Promise<string | null> {
  const entry = await siteFile(name);
  return entry ? entrySourceSha256(entry) : null;
}

/**
 * The site's file names of recording `recordingId`, in the order they are
 * looked up: the gzip copy (the home's runs), then plain JSON (the episodes).
 */
export function recordingFileNames(recordingId: string): [string, string] {
  return [`${recordingId}.json.gz`, `${recordingId}.json`];
}

/** sha256 of the run's full JSON behind the site's recording `recordingId`; null if the manifest lists neither file. */
export async function recordingSourceSha256(recordingId: string): Promise<string | null> {
  const files = await siteFiles();
  for (const name of recordingFileNames(recordingId)) {
    const entry = files.get(name);
    if (entry) return entrySourceSha256(entry);
  }
  return null;
}

/**
 * The sha256 the JSON of site file `name` must have when it is loaded (its
 * manifest entry's `sha256`). Throws, with the reason, when the manifest does
 * not list it: a copy no run is known to have made is never played. `what`
 * names the file in the message.
 */
export async function requireListed(name: string, what: string): Promise<string> {
  const entry = await siteFile(name);
  if (!entry)
    throw new Error(`${what}: ${name} is not in ${SITE_MANIFEST_PATH}, so its run is not known`);
  return entry.sha256;
}

/** The site file name of `url` when it is one of the site's recordings (`recordings/<name>`), else null. */
export function siteRecordingName(url: string): string | null {
  const prefix = assetUrl('recordings/');
  const name = url.startsWith(prefix) ? url.slice(prefix.length) : '';
  return name && !name.includes('/') && name !== 'manifest.json' ? name : null;
}

/**
 * Throws, with the reason, unless `recordingSha256` (what a file made from a
 * run's recording records) is the full JSON behind the site's recording
 * `recordingId`. `what` names the file in the message.
 */
export async function requireMadeFrom(
  recordingId: string,
  recordingSha256: string,
  what: string,
): Promise<void> {
  const source = await recordingSourceSha256(recordingId);
  if (source === null)
    throw new Error(
      `${what}: the recording "${recordingId}" is not in ${SITE_MANIFEST_PATH}, so its run is not known`,
    );
  if (source !== recordingSha256)
    throw new Error(
      `${what} was made from recording ${recordingSha256.slice(0, 12)}…, but this page plays ${source.slice(0, 12)}…`,
    );
}
