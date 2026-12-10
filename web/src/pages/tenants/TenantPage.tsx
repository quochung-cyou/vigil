/**
 * One organisation: its care homes at night as lit miniatures built from
 * each apartment's map (lit by what the apartment reports), the numbers that
 * matter, and the way into each home, the staff app and onboarding.
 */
import { useMemo } from 'react';
import { Link, useNavigate } from 'react-router';
import { useOrg } from '@/data/api/useOrg';
import { DEMO_SLUG } from '@/data/api/session';
import { StageLayout } from '@/pages/StageLayout';
import { CareHomesScene } from '@/scene/tenant/CareHomesScene';
import { Badge } from '@/ui/Badge';
import { Panel } from '@/ui/Panel';
import { StatTile } from '@/ui/StatTile';
import { useHomes } from './useHomes';
import styles from './Org.module.css';

export function TenantPage() {
  const org = useOrg();
  const navigate = useNavigate();
  const sites = useMemo(() => org.tenant?.sites ?? [], [org.tenant]);
  const homes = useHomes(org, sites);
  const t = org.tenant;
  if (org.error) {
    return (
      <StageLayout
        scene={null}
        playback={false}
        topLeft={
          <Panel title="Organisation">
            <p className={styles.error}>{org.error.message}</p>
            <Link className={styles.ghost} to="/tenants">
              All organisations
            </Link>
          </Panel>
        }
      />
    );
  }
  const c = t?.counts;
  const writable = org.source.kind === 'live' && (t?.role === 'Admin' || t?.role === 'Nurse');
  return (
    <StageLayout
      playback={false}
      ready={t !== null}
      scene={
        t ? (
          <CareHomesScene
            homes={homes}
            onSelect={(id) => void navigate(`/t/${org.slug}/s/${id}`)}
          />
        ) : null
      }
      topLeft={
        <div className={styles.chips}>
          <Badge>{t?.name ?? 'Loading'}</Badge>
          {org.slug === DEMO_SLUG ? (
            <Badge tone="neutral">Demo · simulated devices, replayed night</Badge>
          ) : null}
        </div>
      }
      left={
        c ? (
          <Panel title="Now">
            <div className={styles.kpis}>
              <StatTile label="Care homes" value={c.sites} />
              <StatTile label="Residents" value={c.residents} />
              <StatTile label="Live apartments" value={`${c.apartmentsLive}/${c.apartments}`} />
              <StatTile label="Devices online" value={`${c.devicesOnline}/${c.devices}`} />
              <StatTile label="Open alarms" value={c.openAlarms} />
            </div>
            <div className={styles.chips}>
              <Link className={styles.button} to={`/t/${org.slug}/staff`}>
                Staff app
              </Link>
              <Link className={styles.ghost} to={`/t/${org.slug}/onboarding`}>
                {writable ? 'Onboard a home' : 'Onboarding'}
              </Link>
            </div>
          </Panel>
        ) : null
      }
      right={
        t ? (
          <Panel title="Care homes">
            <ul className={styles.list}>
              {t.sites.map((s) => (
                <li key={s.id}>
                  <Link
                    to={`/t/${org.slug}/s/${s.id}`}
                    className={styles.card}
                    data-tone={s.counts.openAlarms > 0 ? 'warning' : undefined}
                  >
                    <div className={styles.cardHead}>
                      <strong>{s.name}</strong>
                      <span className={styles.muted}>{s.timezone}</span>
                    </div>
                    <span className={styles.muted}>
                      {s.counts.residents} residents · {s.counts.apartmentsLive}/
                      {s.counts.apartments} live · {s.counts.openAlarms} open alarms
                    </span>
                  </Link>
                </li>
              ))}
              {t.sites.length === 0 ? (
                <li className={styles.muted}>No care homes yet. Onboard the first one.</li>
              ) : null}
            </ul>
          </Panel>
        ) : null
      }
    />
  );
}
