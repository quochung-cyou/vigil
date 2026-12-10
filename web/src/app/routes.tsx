/**
 * Route table. Hash routing keeps the static build host-agnostic (no server
 * rewrites for deep links). Every page is code-split; the 3D pages pull in
 * three.js only when visited.
 */
import { createHashRouter, type RouteObject } from 'react-router';
import { AppShell } from './AppShell';
import { RouteError } from './RouteError';
import { PageLoading } from './PageLoading';
import { registerPagePrefetch } from './pagePrefetch';
import { registerRoutes } from './prefetch';

export interface RouteHandle {
  /** Title shown in the top bar. */
  title: string;
  /** Full-bleed page: no scroll container, chrome floats over the content. */
  immersive?: boolean;
  /** Show the recording's playback bar (default true). */
  playback?: boolean;
  /** Show the night episode's scenario, alarm and clock in the top bar (default: = playback). */
  episode?: boolean;
  /** A page before any organisation (a device's pairing link, a staff invitation): not the Demo's. */
  outsideOrg?: boolean;
}

const handle = (h: RouteHandle) => h;

/** Retired routes keep working (docs/SITE_MAP.md): they redirect to the view that replaced them. */
const redirect =
  (name: 'CareHomeRedirect' | 'TwinRedirect' | 'FamilyRedirect' | 'DemoSiteRedirect') => () =>
    import('./redirects').then((m) => ({ Component: m[name] }));

const pages: RouteObject[] = [
  {
    index: true,
    handle: handle({ title: 'Care home', immersive: true, playback: false }),
    lazy: redirect('CareHomeRedirect'),
  },
  {
    path: 'twin/:episodeId?',
    handle: handle({ title: 'Resident', immersive: true, playback: false }),
    lazy: redirect('TwinRedirect'),
  },
  {
    path: 'wing',
    // Old links: the care home is the Demo's site page (docs/SITE_MAP.md).
    handle: handle({ title: 'Care home', immersive: true, episode: false }),
    lazy: redirect('DemoSiteRedirect'),
  },
  {
    path: 'ward',
    // The Ward merged into the care home: old links open it, zoomed into their room.
    handle: handle({ title: 'Care home', immersive: true, episode: false }),
    lazy: redirect('DemoSiteRedirect'),
  },
  {
    // The one apartment view (staff lens; `?lens=family` for relatives), opened from the care home.
    path: 'resident/:residentId?',
    handle: handle({ title: 'Resident', immersive: true }),
    lazy: () => import('@/pages/ResidentPage').then((m) => ({ Component: m.ResidentPage })),
  },
  {
    path: 'family/:residentId?',
    handle: handle({ title: 'Family view', immersive: true, playback: false }),
    lazy: redirect('FamilyRedirect'),
  },
  {
    path: 'system',
    handle: handle({ title: 'System', immersive: true, playback: false }),
    lazy: () => import('@/pages/SystemPage').then((m) => ({ Component: m.SystemPage })),
  },
  {
    path: 'hardware',
    handle: handle({ title: 'Hardware', immersive: true, playback: false }),
    lazy: () => import('@/pages/HardwarePage').then((m) => ({ Component: m.HardwarePage })),
  },
  {
    path: 'physics',
    handle: handle({ title: 'Physics', immersive: true }),
    lazy: () => import('@/pages/PhysicsPage').then((m) => ({ Component: m.PhysicsPage })),
  },
  {
    path: 'perception',
    handle: handle({ title: 'Perception', playback: false }),
    lazy: () =>
      import('@/pages/perception/PerceptionPage').then((m) => ({ Component: m.PerceptionPage })),
  },
  // Organisations (Vigil Cloud): the Demo reads its snapshot, the others the live service.
  {
    path: 'tenants',
    handle: handle({ title: 'Organisations', playback: false }),
    lazy: () => import('@/pages/tenants/TenantsPage').then((m) => ({ Component: m.TenantsPage })),
  },
  {
    path: 't/:tenant',
    handle: handle({ title: 'Organisation', immersive: true, playback: false }),
    lazy: () => import('@/pages/tenants/TenantPage').then((m) => ({ Component: m.TenantPage })),
  },
  {
    // The Demo's care home plays its replayed night: the building in 3D and the playback bar.
    path: 't/demo/s/:site',
    handle: handle({ title: 'Care home', immersive: true, episode: false }),
    lazy: () => import('@/pages/tenants/SitePage').then((m) => ({ Component: m.SitePage })),
  },
  {
    path: 't/:tenant/s/:site',
    handle: handle({ title: 'Care home', playback: false }),
    lazy: () => import('@/pages/tenants/SitePage').then((m) => ({ Component: m.SitePage })),
  },
  {
    // The Demo's apartments are the simulated home's: the Twin.
    path: 't/demo/a/:apt',
    handle: handle({ title: 'Digital twin', immersive: true }),
    lazy: () =>
      import('@/pages/tenants/ApartmentPage').then((m) => ({ Component: m.ApartmentPage })),
  },
  {
    path: 't/:tenant/a/:apt',
    handle: handle({ title: 'Apartment', playback: false }),
    lazy: () =>
      import('@/pages/tenants/ApartmentPage').then((m) => ({ Component: m.ApartmentPage })),
  },
  {
    path: 't/:tenant/r/:resident/insights',
    handle: handle({ title: 'Insights', playback: false }),
    lazy: () => import('@/pages/tenants/InsightsPage').then((m) => ({ Component: m.InsightsPage })),
  },
  {
    path: 't/:tenant/staff',
    handle: handle({ title: 'Staff app', playback: false }),
    lazy: () => import('@/pages/tenants/StaffAppPage').then((m) => ({ Component: m.StaffAppPage })),
  },
  {
    path: 't/:tenant/onboarding',
    handle: handle({ title: 'Onboarding', playback: false }),
    lazy: () =>
      import('@/pages/onboarding/OnboardingPage').then((m) => ({ Component: m.OnboardingPage })),
  },
  {
    // A device sticker's QR code opened by a phone's camera: pairs it in onboarding.
    path: 'pair',
    handle: handle({ title: 'Pair a device', playback: false, outsideOrg: true }),
    lazy: () => import('@/pages/onboarding/PairPage').then((m) => ({ Component: m.PairPage })),
  },
  {
    // A staff invitation's sign-in link: join the organisation with the role it names.
    path: 'invite',
    handle: handle({ title: 'Invitation', playback: false, outsideOrg: true }),
    lazy: () => import('@/pages/onboarding/InvitePage').then((m) => ({ Component: m.InvitePage })),
  },
  {
    path: '*',
    handle: handle({ title: 'Not found' }),
    lazy: () => import('@/pages/NotFoundPage').then((m) => ({ Component: m.NotFoundPage })),
  },
];

// Links prefetch their page's code and data on pointer-enter and focus (prefetch.ts).
registerRoutes(pages);
registerPagePrefetch();

export const router = createHashRouter([
  {
    path: '/',
    element: <AppShell />,
    errorElement: <RouteError />,
    hydrateFallbackElement: <PageLoading />,
    children: pages,
  },
]);
