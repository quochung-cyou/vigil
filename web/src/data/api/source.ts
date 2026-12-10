/**
 * Where the dashboard reads Vigil Cloud from. Two sources, one shape:
 *
 * - `live`: the service itself (`/api/v1/...` on this origin, or
 *   VITE_VIGIL_API), with the signed-in account's bearer token;
 * - `snapshot`: the Demo tenant's export (web/public/tenants, written by
 *   `vigil_cloud export` with the service's own handlers), where the file
 *   for `GET /api/v1/t/demo` is `tenants/api/v1/t/demo.json`. It is
 *   read-only: the Demo is a replayed night.
 */
import { assetUrl } from '@/data/config';
import { trackedFetch, trackParse } from '@/data/load/loadProgress';

export type ApiSourceKind = 'live' | 'snapshot';

/** A non-2xx reply: the service's `{ error, message }`, or a transport failure (status 0). */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

export interface ApiSource {
  readonly kind: ApiSourceKind;
  get<T>(path: string): Promise<T>;
  /** A binary resource (a robot's mapping run): the body's bytes. */
  getBytes(path: string): Promise<ArrayBuffer>;
  post<T>(path: string, body?: unknown): Promise<T>;
  /** Change part of a resource (the cloud's PATCH, e.g. a home's details). */
  patch<T>(path: string, body: unknown): Promise<T>;
}

export type FetchLike = (input: string, init?: RequestInit) => Promise<Response>;

async function errorOf(res: Response): Promise<ApiError> {
  let code = 'http_error';
  let message = `${res.status} ${res.statusText}`;
  try {
    const body = (await res.json()) as { error?: unknown; message?: unknown };
    if (typeof body.error === 'string') code = body.error;
    if (typeof body.message === 'string') message = body.message;
  } catch {
    // Not a JSON error body; keep the status line.
  }
  return new ApiError(res.status, code, message);
}

/** The snapshot file that holds `GET path` ("/api/v1/t/demo" → "<base>/api/v1/t/demo.json"). */
export function snapshotFile(base: string, path: string): string {
  const clean = path.split('?')[0]?.replace(/^\/+/, '').replace(/\/+$/, '') ?? '';
  return `${base.replace(/\/+$/, '')}/${clean}.json`;
}

export const SNAPSHOT_READ_ONLY =
  'The Demo is a replayed night and cannot be changed. Sign in to your organisation to act.';

export function snapshotSource(
  base = assetUrl('tenants'),
  fetchImpl: FetchLike = fetch,
): ApiSource {
  return {
    kind: 'snapshot',
    async get<T>(path: string): Promise<T> {
      // Through the stage kit's loader, so the page's loader shows real progress (bytes, then parse).
      const key = `tenants:${path}`;
      let got: Awaited<ReturnType<typeof trackedFetch>>;
      try {
        got = await trackedFetch(
          snapshotFile(base, path),
          key,
          'Demo organisation',
          fetchImpl as typeof fetch,
        );
      } catch (e) {
        throw new ApiError(0, 'network', e instanceof Error ? e.message : String(e));
      }
      if (!got.response.ok)
        throw new ApiError(
          got.response.status,
          'not_in_snapshot',
          `${path} is not in the Demo snapshot`,
        );
      return trackParse(key, () => JSON.parse(new TextDecoder().decode(got.bytes)) as T);
    },
    getBytes(path: string): Promise<ArrayBuffer> {
      return Promise.reject(
        new ApiError(404, 'not_in_snapshot', `${path} is not in the Demo snapshot`),
      );
    },
    post<T>(): Promise<T> {
      return Promise.reject(new ApiError(405, 'read_only', SNAPSHOT_READ_ONLY));
    },
    patch<T>(): Promise<T> {
      return Promise.reject(new ApiError(405, 'read_only', SNAPSHOT_READ_ONLY));
    },
  };
}

export function liveSource(
  origin: string,
  token: () => string | null,
  fetchImpl: FetchLike = fetch,
): ApiSource {
  async function send(method: string, path: string, body?: unknown): Promise<Response> {
    const headers: Record<string, string> = {};
    const t = token();
    if (t) headers.authorization = `Bearer ${t}`;
    if (body !== undefined) headers['content-type'] = 'application/json';
    let res: Response;
    try {
      res = await fetchImpl(`${origin}${path}`, {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    } catch (e) {
      throw new ApiError(0, 'network', e instanceof Error ? e.message : String(e));
    }
    if (!res.ok) throw await errorOf(res);
    return res;
  }
  async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
    const res = await send(method, path, body);
    if (res.status === 204) return undefined as T;
    return (await res.json()) as T;
  }
  return {
    kind: 'live',
    get: (path) => call('GET', path),
    getBytes: async (path) => (await send('GET', path)).arrayBuffer(),
    post: (path, body) => call('POST', path, body ?? {}),
    patch: (path, body) => call('PATCH', path, body),
  };
}

/** Is a live service answering at `origin`? (`GET /api/v1/health` within `timeoutMs`.) */
export async function probeLive(
  origin: string,
  fetchImpl: FetchLike = fetch,
  timeoutMs = 4000,
): Promise<boolean> {
  const ctrl = typeof AbortController === 'undefined' ? null : new AbortController();
  const timer = ctrl ? setTimeout(() => ctrl.abort(), timeoutMs) : null;
  try {
    const res = await fetchImpl(
      `${origin}/api/v1/health`,
      ctrl ? { signal: ctrl.signal } : undefined,
    );
    if (!res.ok) return false;
    const body = (await res.json()) as { ok?: unknown };
    return body.ok === true;
  } catch {
    return false;
  } finally {
    if (timer) clearTimeout(timer);
  }
}
