/**
 * Fetching and light runtime validation of a Recording file.
 *
 * The generated TypeScript types are trusted for shape; this checks what a
 * stale or truncated file gets wrong in practice: the contract version, the
 * presence of every top-level section, and that frames are in time order.
 */
import type { Recording } from '@/data/contract';
import { isSortedByTime } from '@/data/timeline/frameIndex';
import {
  byTime,
  invalid,
  isObject,
  requireArray,
  requireContractVersion,
  requireNumber,
  requireObject,
  requireTimed,
} from './jsonChecks';
import { bodyText, bytesText, jsonBody } from './jsonBody';
import { trackedFetch, trackParse } from '@/data/load/loadProgress';
import { RecordingError } from './recordingErrors';
import { sha256Hex } from './sha256';

/** Validate parsed JSON as a Recording of the supported contract version. */
export function parseRecording(data: unknown): Recording {
  if (!isObject(data)) throw invalid('the file is not a JSON object');

  const meta = requireObject(data, 'meta', '');
  requireContractVersion(meta, 'Recording');
  requireNumber(meta, 'durationS', 'meta.');
  requireNumber(meta, 'startClockS', 'meta.');
  requireNumber(meta, 'frameRateHz', 'meta.');

  const layout = requireObject(data, 'layout', '');
  for (const key of ['rooms', 'walls', 'openings', 'furniture', 'zones']) {
    requireArray(layout, key, 'layout.');
  }
  requireObject(data, 'robot', '');
  for (const key of ['residents', 'devices', 'sensors']) requireArray(data, key, '');

  const frames = requireTimed(requireArray(data, 'frames', ''), 'frames');
  if (frames.length === 0) throw invalid('it has no frames');
  if (!isSortedByTime(frames)) throw invalid('frames are not in time order');
  const events = requireTimed(requireArray(data, 'events', ''), 'events');
  const breathing = requireTimed(requireArray(data, 'breathing', ''), 'breathing');

  const recording = data as unknown as Recording;
  return {
    ...recording,
    events: byTime(events) as Recording['events'],
    breathing: byTime(breathing) as Recording['breathing'],
  };
}

export type FetchLike = (input: string, init?: { signal?: AbortSignal }) => Promise<Response>;

/** Fetch and validate a recording. Errors are always RecordingError. */
export function loadRecording(
  url: string,
  fetchImpl: FetchLike = (input, init) => fetch(input, init),
  signal?: AbortSignal,
  expectedSha256?: string,
  progress?: LoadLabel,
): Promise<Recording> {
  return loadJsonRecording(url, parseRecording, fetchImpl, signal, expectedSha256, progress);
}

/**
 * Fetch a JSON recording file and validate it with `parse` (any recording
 * kind: episode, wing). With `expectedSha256` (the hash a manifest or day
 * file records for it) a file with other content is refused: a recording
 * from another run is never shown (audit B-23). Errors are always
 * RecordingError.
 */
export async function loadJsonRecording<T>(
  url: string,
  parse: (data: unknown) => T,
  fetchImpl: FetchLike = (input, init) => fetch(input, init),
  signal?: AbortSignal,
  expectedSha256?: string,
  progress?: LoadLabel,
): Promise<T> {
  let response: Response;
  let bytes: Uint8Array | null = null;
  try {
    if (progress) {
      // The stage kit's loader shows real progress: bytes against Content-Length, then parse.
      const href = (input: RequestInfo | URL) =>
        typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
      const tracked = ((input: RequestInfo | URL) =>
        fetchImpl(href(input), signal ? { signal } : undefined)) as typeof fetch;
      ({ response, bytes } = await trackedFetch(url, progress.key, progress.label, tracked, {
        background: progress.background,
      }));
    } else {
      response = await fetchImpl(url, signal ? { signal } : undefined);
    }
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new RecordingError('network', `Could not fetch ${url}: ${reason}`, url);
  }
  const rest = () => readRecording(url, response, bytes, parse, expectedSha256);
  return progress ? trackParse(progress.key, rest) : rest();
}

/** What a tracked load is reported as in the stage loader (data/load/loadProgress). */
export interface LoadLabel {
  key: string;
  label: string;
  /** A prefetch: counted but not shown until a view that needs it joins (loadProgress promote). */
  background?: boolean;
}

async function readRecording<T>(
  url: string,
  response: Response,
  bytes: Uint8Array | null,
  parse: (data: unknown) => T,
  expectedSha256?: string,
): Promise<T> {
  if (response.status === 404) {
    throw new RecordingError('not-found', `No recording at ${url}.`, url);
  }
  if (!response.ok) {
    throw new RecordingError(
      'network',
      `Fetching ${url} failed with HTTP ${response.status}.`,
      url,
    );
  }
  let data: unknown;
  try {
    if (expectedSha256) {
      const text = bytes ? await bytesText(bytes) : await bodyText(response);
      const sha = await sha256Hex(text);
      if (sha !== expectedSha256) {
        throw new RecordingError(
          'invalid',
          `Recording at ${url} is not the expected file (sha256 ${sha}, expected ${expectedSha256}).`,
          url,
        );
      }
      data = JSON.parse(text) as unknown;
    } else {
      data = bytes ? (JSON.parse(await bytesText(bytes)) as unknown) : await jsonBody(response);
    }
  } catch (error) {
    if (error instanceof RecordingError) throw error;
    // A dev server answers unknown paths with index.html; treat that as missing.
    const type = response.headers.get('content-type') ?? '';
    if (type.includes('text/html')) {
      throw new RecordingError('not-found', `No recording at ${url}.`, url);
    }
    throw new RecordingError('invalid', `Recording at ${url} is not valid JSON.`, url);
  }
  try {
    return parse(data);
  } catch (error) {
    if (error instanceof RecordingError) {
      throw new RecordingError(error.kind, error.message, url);
    }
    throw error;
  }
}
