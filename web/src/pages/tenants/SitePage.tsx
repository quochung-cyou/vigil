/**
 * The care home (docs/SITE_MAP.md, `/t/:tenant/s/:site`): the one page for a
 * site. What the product reported (status cards, staff calls, breathing)
 * reads the API shapes as they stood at one instant. For the Demo that
 * instant follows the playback time, and the building in 3D shows the
 * simulated night beside it: the simulation lens, labelled, never mixed into
 * the cards. The building comes from scene/home and data/home; with it, the
 * room nodes' scores room by room and `?apt=` (open on one apartment), which
 * the Ward had before it merged into this page.
 */
import { useMemo, useState, type ReactNode } from 'react';
import { Link, useParams } from 'react-router';
import type { SiteView } from '@/data/contract';
import { demoInstant } from '@/data/api/playback';
import { useOrg, type Org } from '@/data/api/useOrg';
import { isRecordingError } from '@/data/feeds/recordingErrors';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { useTimelineClaim } from '@/data/store/useTimelineClaim';
import { wingTimeline } from '@/data/home/wingDerive';
import { useWing, useWingStore } from '@/data/home/wingStore';
import { useWingViewStore } from '@/data/home/wingViewStore';
import { RECORD_COMMAND } from '@/app/recordCommand';
import { PageLayout } from '@/pages/PageLayout';
import { StageLayout } from '@/pages/StageLayout';
import { PostureSourceBadge } from '@/pages/wing/PostureSourceBadge';
import { RoomNodeScores } from '@/pages/wing/RoomNodeScores';
import { useApartmentParam } from '@/pages/wing/useApartmentParam';
import { WingViewControls } from '@/pages/wing/WingViewControls';
import { HomeScene } from '@/scene/home/HomeScene';
import { Badge } from '@/ui/Badge';
import { EmptyState } from '@/ui/EmptyState';
import { useAfterPaint } from '@/ui/hooks/useAfterPaint';
import { useAttributeReady } from '@/ui/hooks/useAttributeReady';
import { Panel } from '@/ui/Panel';
import { StagePlaceholder } from '@/ui/StagePlaceholder';
import { BreathingCard, SiteCounts, StaffCalls, StatusCards } from './site/SiteNow';
import { useSiteNow, type ApartmentNow, type SiteNow } from './site/useSiteNow';
import styles from './Org.module.css';

/** [D] A live site's breathing card shows the last two hours. */
const LIVE_SPAN_S = 2 * 3600;

const SIMULATION_NOTE =
  'The building, people and robots in 3D are the simulated night (vigil-wing recording). The cards beside it are what the product reported through Vigil Cloud; they never read the simulation.';

/** The apartment to show first: the selected one, else the first with an open call, else the first. */
function pick(now: SiteNow, selected: string | null): ApartmentNow | null {
  const all = now.units.flatMap((u) => u.apartments);
  return (
    all.find((a) => a.apartment.id === selected) ??
    all.find((a) => a.call !== null) ??
    all[0] ??
    null
  );
}

function SiteLinks({ org, site }: { org: Org; site: SiteView }) {
  return (
    <div className={styles.chips}>
      <Link className={styles.button} to={`/t/${org.slug}/staff`}>
        Staff app
      </Link>
      <Link className={styles.ghost} to={`/t/${org.slug}/onboarding?site=${site.id}`}>
        Commissioning
      </Link>
    </div>
  );
}

function Product({
  org,
  site,
  now,
  at,
  selected,
  onSelect,
  breathing,
}: {
  org: Org;
  site: SiteView;
  now: SiteNow;
  at: number;
  selected: ApartmentNow | null;
  onSelect: (apartmentId: string) => void;
  breathing: ReactNode;
}) {
  const labels = useMemo(
    () => new Map(now.units.flatMap((u) => u.apartments).map((a) => [a.apartment.id, a.apartment.label])),
    [now.units],
  );
  return (
    <>
      <Panel label="Now">
        <SiteCounts site={site} now={now} />
      </Panel>
      <Panel title="Staff calls">
        <StaffCalls
          calls={now.calls}
          labels={labels}
          at={at}
          timeZone={site.timezone}
          simulatedCarers={org.tenant?.demo === true}
        />
      </Panel>
      <Panel title="Apartments">
        {now.error ? <p className={styles.error}>{now.error.message}</p> : null}
        <StatusCards
          now={now}
          at={at}
          tenant={org.slug}
          timeZone={site.timezone}
          selected={selected?.apartment.id ?? null}
          onSelect={onSelect}
        />
      </Panel>
      {selected ? <Panel label="Breathing">{breathing}</Panel> : null}
    </>
  );
}

function LiveSite({ org, site }: { org: Org; site: SiteView }) {
  const now = useSiteNow(org, site, org.now, true);
  const [picked, setPicked] = useState<string | null>(null);
  const selected = pick(now, picked);
  return (
    <PageLayout
      eyebrow={org.tenant?.name}
      heading={site.name}
      lead={`${site.counts.residents} residents · ${site.counts.devicesOnline}/${site.counts.devices} devices online`}
      actions={<SiteLinks org={org} site={site} />}
    >
      <div className={styles.grid}>
        <Product
          org={org}
          site={site}
          now={now}
          at={org.now}
          selected={selected}
          onSelect={setPicked}
          breathing={
            selected ? (
              <BreathingCard
                a={selected}
                x0={org.now - LIVE_SPAN_S * 1000}
                spanS={LIVE_SPAN_S}
                at={org.now}
                timeZone={site.timezone}
              />
            ) : null
          }
        />
      </div>
    </PageLayout>
  );
}

function DemoSite({
  org,
  site,
  nightStart,
  spanS,
}: {
  org: Org;
  site: SiteView;
  nightStart: string;
  spanS: number;
}) {
  const { status, error, wing } = useWing();
  const feed = useWingStore((s) => s.feed);
  // The page is ready (for screenshots) once the building is on screen, not while it loads.
  const [sceneRef, sceneReady] = useAttributeReady<HTMLDivElement>('data-scene-ready');
  const timeline = useMemo(() => (wing ? wingTimeline(wing) : null), [wing]);
  useTimelineClaim(timeline);
  useApartmentParam(wing);
  const t = usePlaybackTime(1);
  const at = demoInstant(nightStart, t);
  const now = useSiteNow(org, site, at, false);
  // One selection for the building and the cards: the site model's apartment id.
  const modelId = useWingViewStore((s) => s.apartmentId);
  const all = now.units.flatMap((u) => u.apartments);
  const selected = pick(
    now,
    all.find((a) => a.apartment.siteModelId !== null && a.apartment.siteModelId === modelId)
      ?.apartment.id ?? null,
  );
  const select = (apartmentId: string) => {
    const m = all.find((a) => a.apartment.id === apartmentId)?.apartment.siteModelId;
    if (m) useWingViewStore.getState().selectApartment(m);
  };
  // The stage, its titles and the product's panels paint first (the stage loader showing the
  // night's real download); the building mounts once that frame is on screen, as its first
  // frame (geometry, batches, uploads) is one long task.
  const mountScene = useAfterPaint(Boolean(wing && feed));
  if (status === 'error' && error) {
    return isRecordingError(error) && error.kind === 'not-found' ? (
      <EmptyState
        icon="replay"
        title="The care-home night has not been recorded yet"
        code={RECORD_COMMAND}
      >
        The building in 3D plays back the care home simulated by the Rust simulator. Run this from{' '}
        <code>web/</code>, then reload.
      </EmptyState>
    ) : (
      <EmptyState title="The care-home recording could not be loaded" code={error.message} />
    );
  }
  return (
    <StageLayout
      ready={sceneReady}
      scene={
        <div ref={sceneRef} className={styles.sceneFill}>
          {wing && feed && mountScene ? (
            <HomeScene wing={wing} feed={feed} />
          ) : (
            <StagePlaceholder label="3D model of the care home, loading" />
          )}
        </div>
      }
      topLeft={
        <div className={styles.stageTop}>
          <span className={styles.secondary}>{org.tenant?.name}</span>
          <h1 className={styles.stageTitle}>{site.name}</h1>
          <span className={styles.lens}>
            <Badge title={SIMULATION_NOTE}>simulation</Badge> the building and people in 3D are the
            simulation; the panels are what the product reported
          </span>
          {wing ? (
            <>
              <RoomNodeScores wing={wing} />
              <PostureSourceBadge source={wing.meta.postureSource} />
              <WingViewControls wing={wing} />
            </>
          ) : null}
          <SiteLinks org={org} site={site} />
        </div>
      }
      right={
        <Product
          org={org}
          site={site}
          now={now}
          at={at}
          selected={selected}
          onSelect={select}
          breathing={
            selected ? (
              <BreathingCard
                a={selected}
                x0={Date.parse(nightStart)}
                spanS={spanS}
                at={at}
                timeZone={site.timezone}
                onPick={(x) => usePlaybackStore.getState().seek(x)}
              />
            ) : null
          }
        />
      }
    />
  );
}

export function SitePage() {
  const org = useOrg();
  const { site: siteId = '' } = useParams();
  const site = org.tenant?.sites.find((s) => s.id === siteId) ?? null;
  if (!site) {
    return (
      <PageLayout
        heading="Care home"
        lead={org.loading ? 'Loading…' : 'This care home is not part of the organisation.'}
        ready={!org.loading}
      >
        <Link className={styles.ghost} to={`/t/${org.slug}`}>
          Back to the organisation
        </Link>
      </PageLayout>
    );
  }
  return org.snapshot ? (
    <DemoSite
      org={org}
      site={site}
      nightStart={org.snapshot.nightStart}
      spanS={org.snapshot.nightDurationS}
    />
  ) : (
    <LiveSite org={org} site={site} />
  );
}
