/**
 * Light runtime checks for recording files (episode, wing). The generated
 * TypeScript types are trusted for shape; these catch what a stale or
 * truncated file gets wrong in practice. Failures are RecordingError
 * ('invalid' or 'version').
 */
import { CONTRACT_VERSION } from '@/data/contract';
import { isSortedByTime, type Timed } from '@/data/timeline/frameIndex';
import { RecordingError } from './recordingErrors';

export type JsonObject = Record<string, unknown>;

export function isObject(value: unknown): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function invalid(detail: string): RecordingError {
  return new RecordingError('invalid', `Recording is not valid: ${detail}.`);
}

export function requireObject(parent: JsonObject, key: string, path: string): JsonObject {
  const value = parent[key];
  if (!isObject(value)) throw invalid(`"${path}${key}" is missing or not an object`);
  return value;
}

export function requireArray(parent: JsonObject, key: string, path: string): unknown[] {
  const value = parent[key];
  if (!Array.isArray(value)) throw invalid(`"${path}${key}" is missing or not a list`);
  return value;
}

export function requireNumber(parent: JsonObject, key: string, path: string): number {
  const value = parent[key];
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    throw invalid(`"${path}${key}" is missing or not a number`);
  }
  return value;
}

export function requireTimed(items: unknown[], name: string): Timed[] {
  items.forEach((item, i) => {
    if (!isObject(item) || typeof item.t !== 'number') throw invalid(`${name}[${i}].t is missing`);
  });
  return items as Timed[];
}

export function byTime<T extends Timed>(items: T[]): T[] {
  return isSortedByTime(items) ? items : [...items].sort((a, b) => a.t - b.t);
}

/** Reject a file written for another contract version, with what to do about it. */
export function requireContractVersion(meta: JsonObject, what: string): void {
  const version = requireNumber(meta, 'contractVersion', 'meta.');
  if (version !== CONTRACT_VERSION) {
    throw new RecordingError(
      'version',
      `${what} uses contract version ${version}, this site understands version ${CONTRACT_VERSION}. ` +
        'Regenerate the recording with the current simulator, or update the website.',
    );
  }
}
