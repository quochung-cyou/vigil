import { Suspense, useLayoutEffect, useRef, type RefObject } from 'react';
import { Outlet, useMatches } from 'react-router';
import { PlaybackBar } from '@/dashboard/playback/PlaybackBar';
import { ErrorBoundary } from '@/ui/ErrorBoundary';
import { NavRail } from './NavRail';
import { PageLoading } from './PageLoading';
import type { RouteHandle } from './routes';
import { RouteProgress } from './RouteProgress';
import { TopBar } from './TopBar';
import { useUrlPlayback } from './useUrlPlayback';
import styles from './AppShell.module.css';

function isRouteHandle(value: unknown): value is RouteHandle {
  return typeof value === 'object' && value !== null && 'title' in value;
}

function useRouteHandle(): RouteHandle {
  const matches = useMatches();
  for (let i = matches.length - 1; i >= 0; i--) {
    const h = matches[i]?.handle;
    if (isRouteHandle(h)) return h;
  }
  return { title: 'Vigil' };
}

/**
 * A bar's height as it is, as the custom property `name` on the shell's main column: the top bar
 * (`--topbar-block`: one row, or two when the scenario line wraps), below which an immersive page's
 * stage starts, and the playback dock (`--playback-block`: one row, or two in a narrow column),
 * above which it ends. `shown`: the bar is on this page (the dock is not on every page).
 */
function useBlockSize(
  main: RefObject<HTMLElement>,
  bar: RefObject<HTMLElement>,
  name: string,
  shown = true,
) {
  useLayoutEffect(() => {
    const el = bar.current;
    if (!el || !shown) {
      main.current?.style.removeProperty(name);
      return undefined;
    }
    const measure = () =>
      main.current?.style.setProperty(name, `${Math.ceil(el.getBoundingClientRect().height)}px`);
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    measure();
    return () => observer.disconnect();
  }, [main, bar, name, shown]);
}

/** Navigation rail, top bar, page content and the shared playback bar. */
export function AppShell() {
  const route = useRouteHandle();
  useUrlPlayback();
  const immersive = route.immersive === true;
  const mainRef = useRef<HTMLDivElement>(null);
  const barRef = useRef<HTMLElement>(null);
  const dockRef = useRef<HTMLDivElement>(null);
  const playback = route.playback !== false;
  useBlockSize(mainRef, barRef, '--topbar-block');
  useBlockSize(mainRef, dockRef, '--playback-block', playback);
  return (
    <div className={styles.shell}>
      <NavRail />
      <div ref={mainRef} className={styles.main} data-immersive={immersive || undefined}>
        <RouteProgress />
        <TopBar
          title={route.title}
          floating={immersive}
          episode={route.episode ?? route.playback !== false}
          barRef={barRef}
        />
        <main className={styles.content} id="content">
          <ErrorBoundary area={route.title}>
            <Suspense fallback={<PageLoading />}>
              <Outlet />
            </Suspense>
          </ErrorBoundary>
        </main>
        {playback ? (
          <div ref={dockRef} className={styles.dock}>
            <PlaybackBar />
          </div>
        ) : null}
      </div>
    </div>
  );
}
