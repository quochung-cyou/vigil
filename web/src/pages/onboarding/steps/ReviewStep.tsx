/**
 * Step 4, check the map: for each apartment whose map has arrived, the care
 * zones the robot proposes (the area beside the bed where getting up is
 * noticed, the bathroom door, the ways out). Staff keep or reject each one
 * (none is kept by default), correct a zone's shape, and add a way out the
 * map missed (ZoneReview); confirming makes the map the apartment's own.
 * Then the installer checks every way out on site against the confirmed
 * map (ExitsCheck): until that is signed off, its doors and windows are
 * UNWATCHED and the apartment cannot go live. So it is for the rooms the
 * robot drives (StepDownsCheck, ledger N-31): none may have a step-down.
 */
import { useSearchParams } from 'react-router';
import type { SiteMap } from '@/data/contract';
import { needsConfirmation, objectCaption, objectTitle } from '@/scene/mapping/objectWords';
import { Icon } from '@/ui/icons/Icon';
import type { StepProps } from '../useWizard';
import { ExitsCheck } from './ExitsCheck';
import { exitsOf } from './exits';
import { StepDownsCheck } from './StepDownsCheck';
import { stepDownsOf } from './stepDowns';
import { useMapInView, useRobotMap } from './mapInView';
import { ZoneReview } from './ZoneReview';
import styles from '../Wizard.module.css';

export function ReviewStep({ w, next, go }: StepProps) {
  const inView = useMapInView(w);
  const robotMap = useRobotMap(w, inView.apartment);
  if (!w.site) return <p className={styles.note}>Create the home first (step 1).</p>;
  const drafts = w.apartments.filter((a) => a.draftMap);
  const checked = w.apartments.filter((a) => a.map && !a.draftMap);
  return (
    <div className={styles.task}>
      <p className={styles.stepEyebrow}>Step 4 of 7</p>
      <h2 className={styles.heading}>Check the map</h2>
      <p className={styles.lead}>
        The robot proposes where the care zones are. Keep the ones that are right and reject the
        rest; nothing is kept until you say so. Then check every way out on site.
      </p>
      {w.act.error ? <p className={styles.error}>{w.act.error}</p> : null}
      {drafts.length === 0 ? (
        <p className={styles.note}>
          {checked.length === w.apartments.length && checked.length > 0
            ? 'Every map is checked.'
            : 'No map is waiting to be checked. Maps arrive here when a robot finishes mapping (step 3).'}
        </p>
      ) : (
        <>
          {drafts.length > 1 ? (
            <div className={styles.chips} role="group" aria-label="Apartment in view">
              {drafts.map((a) => (
                <button
                  key={a.id}
                  type="button"
                  className={styles.choice}
                  aria-pressed={inView.apartment?.id === a.id}
                  onClick={() => inView.choose(a.id)}
                >
                  {a.label}
                </button>
              ))}
            </div>
          ) : null}
          {inView.apartment?.draftMap ? (
            <>
              {robotMap.map ? <Objects map={robotMap.map} /> : null}
              <ZoneReview
                key={`${inView.apartment.id} ${inView.apartment.draftMap.id}`}
                w={w}
                a={inView.apartment}
              />
            </>
          ) : (
            <p className={styles.note}>Pick an apartment whose map has arrived.</p>
          )}
        </>
      )}
      {checked.length ? (
        <p className={styles.muted}>Checked: {checked.map((a) => a.label).join(', ')}.</p>
      ) : null}
      {checked.map((a) => {
        const ex = exitsOf(w.commissioning, a.id);
        const sd = stepDownsOf(w.commissioning, a.id);
        return (
          <div key={a.id} className={styles.task}>
            {ex ? <ExitsCheck w={w} a={a} ex={ex} /> : null}
            {sd ? <StepDownsCheck w={w} a={a} sd={sd} /> : null}
          </div>
        );
      })}
      <div className={styles.actions}>
        <button
          type="button"
          className={styles.primary}
          onClick={next}
          disabled={checked.length === 0}
        >
          On to the residents
          <Icon name="arrowRight" size={16} />
        </button>
        {drafts.length === 0 && checked.length < w.apartments.length ? (
          <button type="button" className={styles.secondary} onClick={() => go('map')}>
            See the mapping
          </button>
        ) : null}
      </div>
    </div>
  );
}

/** The objects the robot is not sure of, and what it measured of the one picked in the 3D view. */
function Objects({ map }: { map: SiteMap }) {
  const [params, setParams] = useSearchParams();
  const unsure = map.furniture.filter((f) => needsConfirmation(f, null));
  const picked = map.furniture.find((f) => f.item.id === params.get('obj')) ?? null;
  const pick = (id: string) => {
    const p = new URLSearchParams(params);
    p.set('obj', id);
    setParams(p, { replace: true });
  };
  return (
    <section className={styles.panel}>
      <h3 className={styles.panelTitle}>The furniture it found</h3>
      <p className={styles.body}>
        {unsure.length
          ? `The robot is not sure about ${unsure.length} of ${map.furniture.length} objects; they are amber in the map. Look at each one.`
          : `The robot is sure of all ${map.furniture.length} objects.`}
      </p>
      {unsure.length ? (
        <div className={styles.chips}>
          {unsure.map((f) => (
            <button
              key={f.item.id}
              type="button"
              className={styles.choice}
              aria-pressed={picked?.item.id === f.item.id}
              onClick={() => pick(f.item.id)}
            >
              {objectTitle(f.item.kind, f, true)}
            </button>
          ))}
        </div>
      ) : null}
      {picked ? (
        <p className={styles.note}>
          <strong>{objectTitle(picked.item.kind, picked, needsConfirmation(picked, null))}</strong>{' '}
          {objectCaption(picked)}.
        </p>
      ) : null}
    </section>
  );
}
