/**
 * `/pair?serial=…&code=…&kind=…`: a device sticker's QR code opened by a
 * phone's own camera. It hands the sticker to the onboarding devices step
 * of the organisation it is for: the signed-in manager's organisation, or
 * the one they pick; signing in first comes back here.
 */
import { useEffect } from 'react';
import { Link, Navigate, useSearchParams } from 'react-router';
import { useSession } from '@/data/api/session';
import { PageLayout } from '@/pages/PageLayout';
import { PageLoading } from '@/app/PageLoading';
import { KIND_WORDS } from './deviceWords';
import { labelFromParams, pairPath } from './claimQr';
import styles from './Wizard.module.css';

export function PairPage() {
  const [params] = useSearchParams();
  const label = labelFromParams(params);
  const live = useSession((s) => s.live);
  const me = useSession((s) => s.me);
  const tenants = useSession((s) => s.tenants);
  const checkLive = useSession((s) => s.checkLive);
  useEffect(() => {
    void checkLive();
  }, [checkLive]);
  if (!label) {
    return (
      <PageLayout heading="This link is not a device sticker">
        <p className={styles.note}>
          A pairing link has the device’s serial and code. Scan the sticker again, or type its code
          in onboarding.
        </p>
      </PageLayout>
    );
  }
  const what = label.kind ? KIND_WORDS[label.kind].name : 'Device';
  const here = pairPath(label);
  if (live === 'unknown' || live === 'checking')
    return <PageLoading label="Connecting to Vigil Cloud" />;
  if (live === 'unavailable') {
    return (
      <PageLayout heading={`${what} ${label.serial}`}>
        <p className={styles.note}>
          Vigil Cloud is not reachable from here. Check the internet connection.
        </p>
        <div className={styles.actions}>
          <button type="button" className={styles.primary} onClick={() => void checkLive()}>
            Try again
          </button>
        </div>
      </PageLayout>
    );
  }
  const managed = tenants.filter((t) => t.role === 'Admin');
  const target = (slug: string) => {
    const p = new URLSearchParams({ step: 'devices', serial: label.serial, code: label.code });
    if (label.kind) p.set('kind', label.kind);
    return `/t/${slug}/onboarding?${p.toString()}`;
  };
  if (me?.account && managed.length === 1 && managed[0])
    return <Navigate to={target(managed[0].slug)} replace />;
  return (
    <PageLayout heading={`Pair ${what.toLowerCase()} ${label.serial}`}>
      <div className={styles.panel}>
        {!me?.account ? (
          <>
            <p className={styles.body}>Sign in as the home’s manager to pair this device.</p>
            <div className={styles.actions}>
              <Link className={styles.primary} to={`/tenants?next=${encodeURIComponent(here)}`}>
                Sign in
              </Link>
            </div>
          </>
        ) : managed.length === 0 ? (
          <>
            <p className={styles.body}>
              You do not manage an organisation yet. Create one, then scan the sticker again.
            </p>
            <div className={styles.actions}>
              <Link className={styles.primary} to={`/tenants?next=${encodeURIComponent(here)}`}>
                Create your organisation
              </Link>
            </div>
          </>
        ) : (
          <>
            <p className={styles.body}>Which organisation is it for?</p>
            <div className={styles.actions}>
              {managed.map((t) => (
                <Link key={t.id} className={styles.secondary} to={target(t.slug)}>
                  {t.name}
                </Link>
              ))}
            </div>
          </>
        )}
      </div>
    </PageLayout>
  );
}
