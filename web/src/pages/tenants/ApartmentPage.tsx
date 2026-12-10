/**
 * One apartment (docs/SITE_MAP.md, `/t/:tenant/a/:apt`): not a second
 * apartment view. The cloud apartment names its site model id
 * (`ApartmentView.siteModelId`); for the Demo that is the simulated home's
 * apartment, so this opens the resident view of its resident (DAY), which
 * plays that apartment's recording of the home run. Other organisations'
 * apartments have no simulated twin: the page says so and leads to their
 * care home.
 */
import { Link, Navigate, useParams, useSearchParams } from 'react-router';
import { residentPath } from '@/app/paths';
import { DEMO_SLUG } from '@/data/api/session';
import { useOrg } from '@/data/api/useOrg';
import { residentOfApartment } from '@/data/home/apartments';
import { useWing } from '@/data/home/wingStore';
import { PageLoading } from '@/app/PageLoading';
import { PageLayout } from '@/pages/PageLayout';
import { EmptyState } from '@/ui/EmptyState';
import styles from './Org.module.css';

/** The Demo's apartment is the simulated home's `siteModelId`: open its resident's view. */
function DemoApartment({ siteModelId, label }: { siteModelId: string; label: string }) {
  const { status, error, wing } = useWing();
  // The link's lens, time and view carry over to the resident view (`?lens=family`).
  const [params] = useSearchParams();
  if (status === 'error' && error)
    return <EmptyState title="The care home could not be loaded" code={error.message} />;
  if (!wing) return <PageLoading label={`Opening ${label}`} />;
  const resident = residentOfApartment(wing, siteModelId);
  if (!resident)
    return <EmptyState title={`${label} has no resident in the simulated home`} code={siteModelId} />;
  return <Navigate to={residentPath(resident, { keep: params })} replace />;
}

export function ApartmentPage() {
  const org = useOrg();
  const { apt = '' } = useParams();
  const site = org.tenant?.sites.find((s) => s.units.some((u) => u.apartments.some((a) => a.id === apt)));
  const apartment = site?.units.flatMap((u) => u.apartments).find((a) => a.id === apt) ?? null;
  if (!apartment || !site) {
    if (org.loading) return <PageLoading label="Loading the apartment" />;
    return (
      <PageLayout heading="Apartment" lead="This apartment is not part of the organisation.">
        <Link className={styles.ghost} to={`/t/${org.slug}`}>
          Back to the organisation
        </Link>
      </PageLayout>
    );
  }
  if (org.slug === DEMO_SLUG && apartment.siteModelId !== null)
    return <DemoApartment siteModelId={apartment.siteModelId} label={apartment.label} />;
  return (
    <EmptyState icon="twin" title={`${apartment.label}'s 3D twin`}>
      The twin is the simulated home&rsquo;s apartment, so only the Demo has one. Its state, calls
      and breathing are on <Link to={`/t/${org.slug}/s/${site.id}`}>{site.name}</Link>.
    </EmptyState>
  );
}
