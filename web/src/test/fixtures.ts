/**
 * Gzip recordings in the tests: the site's copies under public/ and the full
 * recordings committed outside the website (`fixtures/` at the repo root, the
 * files of code/crates/vigil-contract/src/fixtures.rs). `?raw` cannot carry
 * gzip, so a test imports the file with `?inline` (a base64 data URL; see
 * vite/gzipAssets.ts) and reads it here, through the site's own inflater.
 *
 *   import nightUrl from '../../../../fixtures/recordings/wing_night_apt-1.json.gz?inline';
 *   const night = await jsonAsset<Recording>(nightUrl);
 */
import { bodyText, jsonBody } from '@/data/feeds/jsonBody';

/** The text of a file imported with `?inline`, inflated when it is gzip. */
export async function textAsset(inlineUrl: string): Promise<string> {
  return bodyText(await fetch(inlineUrl));
}

/** The JSON of a file imported with `?inline`, inflated when it is gzip. */
export async function jsonAsset<T = unknown>(inlineUrl: string): Promise<T> {
  return (await jsonBody(await fetch(inlineUrl))) as T;
}
