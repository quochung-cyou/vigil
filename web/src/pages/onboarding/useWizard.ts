/**
 * Everything one onboarding screen reads and does: the organisation, the
 * care home being set up, its devices, members and commissioning, what the
 * signed-in person may do, and one way to call the API (every action is
 * saved at once, so the manager can leave and come back).
 */
import { useCallback, useMemo, useState } from 'react';
import type {
  ApartmentView,
  CommissioningView,
  DeviceView,
  MemberRole,
  MemberView,
  SiteView,
} from '@/data/contract';
import { ApiError } from '@/data/api/source';
import { useOrg, type Org } from '@/data/api/useOrg';
import { invalidateAll, useResource } from '@/data/api/useResource';
import { apartmentsOf, onboardingSteps, type StepKey, type StepState } from './progress';

export interface Action {
  /**
   * POST (or PATCH) `path` (under the organisation) with `body`; resolves to
   * the reply, or null after showing the error.
   */
  run: <T>(
    path: string,
    body: unknown,
    explain?: (e: ApiError) => string | null,
    method?: 'POST' | 'PATCH',
  ) => Promise<T | null>;
  busy: boolean;
  error: string | null;
  clear: () => void;
}

export interface Wizard {
  org: Org;
  /** The organisation's API base, `/api/v1/t/<slug>`. */
  base: string;
  sites: readonly SiteView[];
  site: SiteView | null;
  apartments: ApartmentView[];
  devices: readonly DeviceView[];
  members: readonly MemberView[] | null;
  commissioning: CommissioningView | null;
  steps: StepState[];
  role: MemberRole | null;
  /** May set up the home and its devices, and invite staff (the cloud's rules, api.rs). */
  admin: boolean;
  /** May admit residents, enter care plans and confirm maps. */
  clinical: boolean;
  act: Action;
  /** Read everything again (after an action; the change feed does it for device and alarm changes). */
  refresh: () => void;
}

/** What every step's screen is given. */
export interface StepProps {
  w: Wizard;
  /** Open the next step. */
  next: () => void;
  /** Open a step, optionally of another home (after creating one). */
  go: (key: StepKey, site?: string) => void;
}

/** A thrown API error in plain words: the cloud's message, or the step's own wording. */
export function plainError(e: unknown, explain?: (e: ApiError) => string | null): string {
  if (e instanceof ApiError) {
    const own = explain?.(e);
    if (own) return own;
    if (e.status === 0)
      return 'Vigil Cloud could not be reached. Check this computer’s internet connection and try again.';
    if (e.status === 401)
      return 'Your sign-in has expired. Sign in again to carry on; everything so far is saved.';
    if (e.status === 403)
      return 'Your role in this organisation does not allow this. Ask the organisation’s manager.';
    const m = e.message.trim();
    return m
      ? m.charAt(0).toUpperCase() + m.slice(1) + (/[.!?]$/.test(m) ? '' : '.')
      : 'Something went wrong. Try again.';
  }
  return e instanceof Error ? e.message : String(e);
}

export function useWizard(siteId: string | null): Wizard {
  const org = useOrg();
  const base = `/api/v1/t/${org.slug}`;
  const sites = useMemo(() => org.tenant?.sites ?? [], [org.tenant]);
  const site = sites.find((s) => s.id === siteId) ?? sites[0] ?? null;
  const role = org.tenant?.role ?? null;
  const live = org.source.kind === 'live';
  const admin = live && role === 'Admin';
  const clinical = live && (role === 'Admin' || role === 'Nurse');
  const devices = useResource<DeviceView[]>(
    org.source,
    org.tenant ? `${base}/devices` : null,
    org.version,
  );
  const members = useResource<MemberView[]>(
    org.source,
    admin ? `${base}/members` : null,
    org.version,
  );
  const commissioning = useResource<CommissioningView>(
    org.source,
    site ? `${base}/sites/${site.id}/commissioning` : null,
    org.version,
  );
  const reloadTenant = org.reload;
  const reloadDevices = devices.reload;
  const reloadMembers = members.reload;
  const reloadComm = commissioning.reload;
  const refresh = useCallback(() => {
    invalidateAll();
    reloadTenant();
    reloadDevices();
    reloadMembers();
    reloadComm();
  }, [reloadTenant, reloadDevices, reloadMembers, reloadComm]);

  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const source = org.source;
  const run = useCallback(
    async <T>(
      path: string,
      body: unknown,
      explain?: (e: ApiError) => string | null,
      method: 'POST' | 'PATCH' = 'POST',
    ) => {
      setBusy(true);
      setError(null);
      try {
        const at = path.startsWith('/api/') ? path : `${base}${path}`;
        const out = await (method === 'PATCH'
          ? source.patch<T>(at, body)
          : source.post<T>(at, body));
        refresh();
        return out;
      } catch (e) {
        setError(plainError(e, explain));
        return null;
      } finally {
        setBusy(false);
      }
    },
    [source, base, refresh],
  );
  const clear = useCallback(() => setError(null), []);

  const apartments = useMemo(() => apartmentsOf(site), [site]);
  const deviceList = useMemo(() => devices.data ?? [], [devices.data]);
  const steps = useMemo(
    () =>
      onboardingSteps({
        site,
        devices: deviceList,
        members: members.data,
        commissioning: commissioning.data,
      }),
    [site, deviceList, members.data, commissioning.data],
  );
  return {
    org,
    base,
    sites,
    site,
    apartments,
    devices: deviceList,
    members: members.data,
    commissioning: commissioning.data,
    steps,
    role,
    admin,
    clinical,
    act: { run, busy, error, clear },
    refresh,
  };
}
