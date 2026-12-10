/**
 * Retired routes (docs/SITE_MAP.md, "Retired routes"): old links land on
 * the view that replaced them, at the same moment.
 */
import { Navigate, useParams, useSearchParams } from 'react-router';
import { DEMO_SLUG } from '@/data/api/session';
import { useOrg } from '@/data/api/useOrg';
import { residentOfApartment } from '@/data/home/apartments';
import { useWing } from '@/data/home/wingStore';
import { EmptyState } from '@/ui/EmptyState';
import { PageLoading } from './PageLoading';
import { apartmentNamed, CARE_HOME_PATH, careHomeParams, residentPath, sitePath } from './paths';

/** The old link's deep-link parameters (t, view, paused, speed, hide, still, ...), minus what named the old page. */
function carried(params: URLSearchParams): URLSearchParams {
  const q = new URLSearchParams(params);
  q.delete('apt');
  return q;
}

/** `/`: the Day page retired; the care home is where everything opens from. */
export function CareHomeRedirect() {
  return <Navigate to={CARE_HOME_PATH} replace />;
}

/**
 * `/wing` and `/ward`: the care home is one page per site, so they open the
 * Demo's, `/t/demo/s/<site>`, at the same moment and view (careHomeParams;
 * a Ward link's room waits for the wing, to name its apartment).
 */
export function DemoSiteRedirect() {
  const [params] = useSearchParams();
  const org = useOrg(DEMO_SLUG);
  const { status, wing } = useWing();
  const site = org.tenant?.sites[0];
  const needsWing = params.has('room') && !wing && status !== 'error';
  if (site && !needsWing) {
    return <Navigate to={sitePath(DEMO_SLUG, site.id, careHomeParams(params, wing))} replace />;
  }
  if (org.error) {
    return (
      <EmptyState title="The Demo organisation could not be loaded" code={org.error.message} />
    );
  }
  return <PageLoading label="Opening the care home" />;
}

/** `/twin?apt=N&t=`: the Twin is the resident view of that apartment's resident. */
export function TwinRedirect() {
  const [params] = useSearchParams();
  const { status, wing } = useWing();
  if (status === 'error') return <Navigate to={CARE_HOME_PATH} replace />;
  if (!wing) return <PageLoading label="Opening the apartment" />;
  const apartment = apartmentNamed(wing, params.get('apt'));
  const resident = apartment ? residentOfApartment(wing, apartment) : undefined;
  return (
    <Navigate
      to={resident ? residentPath(resident, { keep: carried(params) }) : CARE_HOME_PATH}
      replace
    />
  );
}

/** `/family/:id`: the family view is a lens of the resident view. */
export function FamilyRedirect() {
  const { residentId } = useParams();
  const [params] = useSearchParams();
  return (
    <Navigate
      to={
        residentId
          ? residentPath(residentId, { keep: carried(params), lens: 'family' })
          : CARE_HOME_PATH
      }
      replace
    />
  );
}
