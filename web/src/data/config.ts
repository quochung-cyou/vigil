/**
 * Runtime configuration from Vite env variables (see `.env.example`).
 * Read once here so the rest of the app never touches `import.meta.env`.
 */

export interface FeedConfig {
  /** The recording the 3D pages replay. */
  recordingUrl: string;
}

export interface EnvLike {
  readonly BASE_URL?: string;
  readonly VITE_VIGIL_RECORDING_URL?: string;
  /** Origin of Vigil Cloud's API (empty: this site's own origin). */
  readonly VITE_VIGIL_API?: string;
}

/**
 * What the Twin plays: apartment 1's night of the home run, the site's gzip copy
 * (`apartmentRecordingPath('apt-1')`; the day's episode file, vigil-day `episode::FILE`).
 */
export const DEFAULT_RECORDING = 'recordings/wing_night_apt-1.json.gz';

function nonEmpty(value: string | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed ? trimmed : null;
}

export function feedConfigFrom(env: EnvLike): FeedConfig {
  const base = env.BASE_URL ?? '/';
  return {
    recordingUrl:
      nonEmpty(env.VITE_VIGIL_RECORDING_URL) ??
      `${base.endsWith('/') ? base : `${base}/`}${DEFAULT_RECORDING}`,
  };
}

export const feedConfig: FeedConfig = feedConfigFrom(import.meta.env);

/**
 * Vigil Cloud's API origin. Empty: the same origin as the site (the
 * deployment serves the API as a function next to the static files).
 */
export function apiOriginFrom(env: EnvLike): string {
  return (nonEmpty(env.VITE_VIGIL_API) ?? '').replace(/\/+$/, '');
}

export const apiOrigin: string = apiOriginFrom(import.meta.env);

/** Site-relative URL of a static asset (works under any base path). */
export function assetUrl(path: string, env: EnvLike = import.meta.env): string {
  const base = env.BASE_URL ?? '/';
  return `${base.endsWith('/') ? base : `${base}/`}${path.replace(/^\//, '')}`;
}
