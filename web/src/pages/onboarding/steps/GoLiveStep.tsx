/**
 * Step 7, go live: per apartment, what is ready and what is still missing,
 * grouped by who supplies it (goLive.ts), with a way back to the step that
 * does it. An apartment goes live by itself once every required item is
 * signed off (vigil-cloud commissioning.rs). The installer's on-site
 * measurements are recorded in the full checklist below.
 */
import type { ApartmentView, CategorySpec, DataCategory } from '@/data/contract';
import { apartmentStatusTone, apartmentStatusWords } from '@/data/api/format';
import { Badge } from '@/ui/Badge';
import { Icon } from '@/ui/icons/Icon';
import { CommissioningForm } from '../CommissioningForm';
import { groupBlockers, WHERE, WHERE_WORDS, type Where } from '../goLive';
import { isStepKey } from '../progress';
import type { StepProps, Wizard } from '../useWizard';
import styles from '../Wizard.module.css';

function signer(spec: CategorySpec | undefined): string {
  if (!spec) return '';
  return spec.signOff === 'Nurse' ? 'signed by a nurse' : 'signed by the manager';
}

export function GoLiveStep({ w, go }: StepProps) {
  if (!w.site) return <p className={styles.note}>Create the home first (step 1).</p>;
  const live = w.apartments.filter((a) => a.status === 'Live').length;
  return (
    <div className={styles.task}>
      <p className={styles.stepEyebrow}>Step 7 of 7</p>
      <h2 className={styles.heading}>Go live</h2>
      <p className={styles.lead}>
        An apartment starts calling your staff as soon as everything below is ready and signed. Here
        is what each one still needs.
      </p>
      <p className={live === w.apartments.length && live > 0 ? styles.ok : styles.note}>
        {live} of {w.apartments.length} apartments are live.
      </p>
      {w.apartments.map((a) => (
        <Apartment key={a.id} w={w} a={a} go={go} />
      ))}
      {w.commissioning ? (
        <details className={`${styles.panel} ${styles.more}`}>
          <summary>The full checklist, for the installer</summary>
          <CommissioningForm
            view={w.commissioning}
            site={w.site}
            apartments={w.apartments}
            role={w.role}
            writable={w.clinical}
            tenant={w.org.slug}
            source={w.org.source}
            onDone={w.refresh}
          />
        </details>
      ) : null}
    </div>
  );
}

function Apartment({ w, a, go }: { w: Wizard; a: ApartmentView; go: StepProps['go'] }) {
  const specs = new Map<DataCategory, CategorySpec>(
    (w.commissioning?.catalogue ?? []).map((s) => [s.category, s]),
  );
  const groups = groupBlockers(a.blockers);
  return (
    <section className={styles.panel}>
      <div className={styles.panelHead}>
        <h3 className={styles.panelTitle}>{a.label}</h3>
        <Badge tone={apartmentStatusTone(a.status)}>{apartmentStatusWords(a.status)}</Badge>
      </div>
      {groups.length === 0 ? (
        <p className={styles.ok}>
          <Icon name="check" size={16} /> Everything is ready.
        </p>
      ) : (
        <ul className={styles.checklist}>
          {groups.map((g) => (
            <li key={g.where} className={styles.checkItem}>
              <span className={styles.count}>{g.items.length}</span>
              <details className={styles.more}>
                <summary>
                  {WHERE_WORDS[g.where]}:{' '}
                  {g.items.length === 1
                    ? WHERE[g.items[0] ?? 'Zones'].words.toLowerCase()
                    : `${g.items.length} things`}
                </summary>
                <ul className={styles.subList}>
                  {g.items.map((c) => (
                    <li key={c}>
                      {WHERE[c].words}{' '}
                      <span className={styles.checkWho}>· {signer(specs.get(c))}</span>
                    </li>
                  ))}
                </ul>
              </details>
              {stepOf(g.where) ? (
                <button
                  type="button"
                  className={`${styles.secondary} ${styles.small}`}
                  onClick={() => go(stepOf(g.where) ?? 'home')}
                >
                  Go there
                </button>
              ) : (
                <span />
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function stepOf(where: Where) {
  return where !== 'live' && isStepKey(where) ? where : null;
}
