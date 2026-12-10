/**
 * The signed-in account, the sources the dashboard reads, and which source
 * serves which organisation:
 *
 * - the Demo tenant (`demo`) is always read from its snapshot, the replayed
 *   night exported with the service's own handlers (deterministic, checked);
 * - every other organisation from the live service, when one answers.
 *
 * The session token is kept in localStorage; it is a bearer token the
 * service can revoke (sign-out deletes it server-side).
 */
import { create } from 'zustand';
import { apiOrigin } from '@/data/config';
import type { AcceptInviteRequest, MeView, SessionView, TenantView } from '@/data/contract';
import { liveSource, probeLive, snapshotSource, type ApiSource } from './source';

export const DEMO_SLUG = 'demo';
const TOKEN_KEY = 'vigil.session.v1';

function readToken(): string | null {
  try {
    return globalThis.localStorage?.getItem(TOKEN_KEY) ?? null;
  } catch {
    return null;
  }
}

function writeToken(token: string | null): void {
  try {
    if (token) globalThis.localStorage?.setItem(TOKEN_KEY, token);
    else globalThis.localStorage?.removeItem(TOKEN_KEY);
  } catch {
    // Private mode: the session lasts for this page only.
  }
}

export type LiveStatus = 'unknown' | 'checking' | 'available' | 'unavailable';

/**
 * [D] Waits, in seconds, between health probes before the live service is
 * called unavailable (one missed probe on slow Wi-Fi is not an outage), and
 * then the quiet re-probe while it is (the change feed's slow poll). It is
 * also probed again when the browser comes back online or the page becomes
 * visible, and on "Try again" (`checkLive`).
 */
export const LIVE_RETRY_S: readonly number[] = [4, 8, 16];
export const LIVE_REPROBE_S = 30;

const sleep = (s: number) => new Promise<void>((done) => setTimeout(done, s * 1000));

export interface SessionState {
  token: string | null;
  me: MeView | null;
  live: LiveStatus;
  /** Organisations the account belongs to (live service), refreshed on sign-in. */
  tenants: readonly TenantView[];
  error: string | null;
  /**
   * Find out whether the live service answers: `checking` while it probes
   * (with retries), then `available` or `unavailable`. Called on every page
   * that needs it and on "Try again"; a no-op once available, and one probe
   * run at a time however many pages ask.
   */
  checkLive: () => Promise<void>;
  signIn: (email: string, password: string) => Promise<void>;
  register: (email: string, password: string, displayName: string) => Promise<void>;
  /** Accept an invitation: signed in as the invited e-mail (no body), or creating that account. */
  acceptInvite: (token: string, account: AcceptInviteRequest) => Promise<void>;
  signOut: () => Promise<void>;
  refresh: () => Promise<void>;
}

export const snapshot: ApiSource = snapshotSource();

export const useSession = create<SessionState>()((set, get) => {
  const live = liveSource(apiOrigin, () => get().token);
  const adopt = async (s: SessionView) => {
    writeToken(s.token);
    set({ token: s.token, me: s.me, error: null });
    await get().refresh();
  };
  let probing: Promise<void> | null = null;
  let reprobe: ReturnType<typeof setTimeout> | null = null;
  const found = async () => {
    set({ live: 'available' });
    await get().refresh();
  };
  // While unavailable: one quiet probe every LIVE_REPROBE_S (the status stays
  // `unavailable` until one answers, so the page does not flicker).
  const scheduleReprobe = () => {
    if (reprobe) clearTimeout(reprobe);
    reprobe = setTimeout(() => {
      reprobe = null;
      if (get().live !== 'unavailable' || probing) return;
      void probeLive(apiOrigin).then((ok) => (ok ? found() : scheduleReprobe()));
    }, LIVE_REPROBE_S * 1000);
  };
  return {
    token: readToken(),
    me: null,
    live: 'unknown',
    tenants: [],
    error: null,
    checkLive() {
      if (get().live === 'available') return Promise.resolve();
      probing ??= (async () => {
        if (reprobe) clearTimeout(reprobe);
        reprobe = null;
        set({ live: 'checking' });
        for (const wait of [0, ...LIVE_RETRY_S]) {
          if (wait) await sleep(wait);
          if (await probeLive(apiOrigin)) return found();
        }
        set({ live: 'unavailable' });
        scheduleReprobe();
      })().finally(() => {
        probing = null;
      });
      return probing;
    },
    async signIn(email, password) {
      await adopt(await live.post<SessionView>('/api/v1/auth/login', { email, password }));
    },
    async register(email, password, displayName) {
      await adopt(
        await live.post<SessionView>('/api/v1/auth/register', { email, password, displayName }),
      );
    },
    async acceptInvite(token, account) {
      await adopt(
        await live.post<SessionView>(
          `/api/v1/invites/${encodeURIComponent(token)}/accept`,
          account,
        ),
      );
    },
    async signOut() {
      if (get().token) await live.post('/api/v1/auth/logout').catch(() => undefined);
      writeToken(null);
      set({ token: null, me: null, tenants: [] });
    },
    async refresh() {
      if (get().live !== 'available') return;
      try {
        const [me, tenants] = await Promise.all([
          live.get<MeView>('/api/v1/me'),
          live.get<TenantView[]>('/api/v1/tenants'),
        ]);
        set({ me, tenants: tenants.filter((t) => t.slug !== DEMO_SLUG), error: null });
      } catch (e) {
        // An expired session: forget it and continue anonymously.
        writeToken(null);
        set({
          token: null,
          me: null,
          tenants: [],
          error: e instanceof Error ? e.message : String(e),
        });
      }
    },
  };
});

// Back online, or the page shown again (a phone woken in a basement office):
// probe again at once if the service was unreachable.
if (typeof window !== 'undefined') {
  const again = () => {
    const s = useSession.getState();
    if (s.live === 'unavailable') void s.checkLive();
  };
  window.addEventListener('online', again);
  globalThis.document?.addEventListener('visibilitychange', () => {
    if (globalThis.document.visibilityState === 'visible') again();
  });
}

/** The live service as an ApiSource (with the current session's token). */
export const liveApi: ApiSource = liveSource(apiOrigin, () => useSession.getState().token);

/** Where an organisation's data comes from. */
export function sourceFor(slug: string): ApiSource {
  return slug === DEMO_SLUG ? snapshot : liveApi;
}
