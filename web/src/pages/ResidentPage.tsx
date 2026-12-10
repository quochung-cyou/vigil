/**
 * One resident's apartment, the site's only apartment view (docs/SITE_MAP.md):
 * opened from the care home, on the care home's clock, playing that
 * apartment's recording of the home run. Two lenses: care staff (the
 * default) and family (`?lens=family`). The Twin, the Day and the Family
 * pages retired into it.
 */
import { useMemo, type ReactNode } from 'react';
import { Navigate, useParams, useSearchParams } from 'react-router';
import { FeedGate } from '@/app/FeedGate';
import { PageLoading } from '@/app/PageLoading';
import { CARE_HOME_PATH, lensFrom } from '@/app/paths';
import type { WingApartment, WingRecording } from '@/data/contract';
import { dayOfRun } from '@/data/day/dayOfRun';
import { useDay } from '@/data/day/useDay';
import { isRecordingError } from '@/data/feeds/recordingErrors';
import { useFeedStore } from '@/data/store/feedStore';
import { residentInfo } from '@/data/store/selectors';
import { useTimelineClaim } from '@/data/store/useTimelineClaim';
import { apartmentOf, apartmentOfResident, useApartmentFeed } from '@/data/home/apartments';
import { wingTimeline } from '@/data/home/wingDerive';
import { useWing } from '@/data/home/wingStore';
import { EmptyState } from '@/ui/EmptyState';
import { FamilyLens } from './resident/family/FamilyLens';
import { StaffLens } from './resident/StaffLens';

/** Renders its children only once the feed plays this apartment's recording (never another's under this name). */
function ApartmentPlaying({
  wing,
  apartment,
  children,
}: {
  wing: WingRecording;
  apartment: WingApartment;
  children: ReactNode;
}) {
  const playing = useFeedStore((s) => apartmentOf(wing, s.world?.meta.id)?.id === apartment.id);
  return playing ? children : <PageLoading label={`Loading ${apartment.name}`} />;
}

function ResidentApartment({ wing, apartment }: { wing: WingRecording; apartment: WingApartment }) {
  useApartmentFeed(apartment.id);
  const [params] = useSearchParams();
  const lens = lensFrom(params.get('lens'));
  const { day } = useDay();
  const run = useMemo(() => {
    const of = day ? dayOfRun(day, apartment) : null;
    return day && of ? { day, of } : null;
  }, [day, apartment]);
  const world = useFeedStore((s) => s.world);
  const resident = world ? residentInfo(world, apartment.residentId) : null;
  return (
    <FeedGate>
      <ApartmentPlaying wing={wing} apartment={apartment}>
        {!resident ? (
          <EmptyState
            title="This apartment's recording does not hold its resident"
            code={apartment.residentId}
          />
        ) : lens === 'family' ? (
          <FamilyLens resident={resident} run={run} />
        ) : (
          <StaffLens resident={resident} apartment={apartment} run={run} />
        )}
      </ApartmentPlaying>
    </FeedGate>
  );
}

export function ResidentPage() {
  const { residentId } = useParams();
  const { status, error, wing } = useWing();
  // One clock with the care home: the same run's timeline drives this view's playback.
  const timeline = useMemo(() => (wing ? wingTimeline(wing) : null), [wing]);
  useTimelineClaim(timeline);
  if (!residentId) return <Navigate to={CARE_HOME_PATH} replace />;
  if (status === 'error' && error) {
    return isRecordingError(error) && error.kind === 'not-found' ? (
      <EmptyState icon="replay" title="The care home has not been recorded yet" />
    ) : (
      <EmptyState title="The care home could not be loaded" code={error.message} />
    );
  }
  if (!wing) return <PageLoading label="Loading the care home" />;
  const apartment = apartmentOfResident(wing, residentId);
  if (!apartment)
    return <EmptyState title="This resident is not in the care home" code={residentId} />;
  return <ResidentApartment wing={wing} apartment={apartment} />;
}
