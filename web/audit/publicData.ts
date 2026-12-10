/** The shipped data (web/public) read from disk, for the audit tests. */
import { existsSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { gunzipSync } from 'node:zlib';
import type { FetchLike } from '@/data/feeds/loadRecording';

const PUBLIC = fileURLToPath(new URL('../public/', import.meta.url));

export async function publicJson<T>(path: string): Promise<T> {
  return JSON.parse(await readFile(PUBLIC + path, 'utf8')) as T;
}

/** A shipped JSON file as published: gzipped (`<path>.gz`) where that exists, else plain. */
export async function publicJsonOrGz<T>(path: string): Promise<T> {
  const gz = PUBLIC + path + '.gz';
  if (existsSync(gz)) return JSON.parse(gunzipSync(await readFile(gz)).toString('utf8')) as T;
  return publicJson<T>(path);
}

/** A fetch that serves public/ paths from disk. */
export const diskFetch: FetchLike = async (input) =>
  new Response(await readFile(PUBLIC + input.replace(/^\.?\//, ''), 'utf8'), {
    status: 200,
    headers: { 'content-type': 'application/json' },
  });
