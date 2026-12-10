/**
 * The recording the site plays (src/data/config.ts DEFAULT_RECORDING), read
 * from public/ by the tools: apartment 1's night of the home run as the site
 * serves it, gzip JSON, keyframed (meta and events complete, frames reduced).
 * Inflated by the site's own reader (Node runs the .ts as is).
 */
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { bytesText } from '../../src/data/feeds/jsonBody.ts';

/** Its path under public/ (DEFAULT_RECORDING; siteRecording.test.mjs keeps them equal). */
export const SITE_RECORDING = 'recordings/wing_night_apt-1.json.gz';

const PUBLIC = fileURLToPath(new URL('../../public/', import.meta.url));

/** The parsed recording. Rejects if the file is missing or not JSON. */
export async function readSiteRecording() {
  return JSON.parse(await bytesText(await readFile(PUBLIC + SITE_RECORDING)));
}
