/**
 * Step 5, residents and their care, entered by staff in plain words: who
 * lives in each apartment (the name staff use; the cloud gives every
 * resident a pseudonym, so no full name is needed), whether they use a
 * walking aid and their fall risk, the care plan's resident profile
 * (vigil-cloud admit_resident). Their routine, alerts and consent follow,
 * as the care-plan items the cloud already keeps (commissioning.rs).
 */
import { useState, type FormEvent } from 'react';
import type { ApartmentView, FallRisk } from '@/data/contract';
import { Icon } from '@/ui/icons/Icon';
import { carePlanEntered, CARE_PLAN_ITEMS } from '../progress';
import type { StepProps, Wizard } from '../useWizard';
import { Choices, type Choice } from '../Choices';
import { carePlanSummary } from '../carePlanItems';
import { CarePlan } from './CarePlan';
import styles from '../Wizard.module.css';

const RISKS: readonly Choice<FallRisk>[] = [
  { value: 'Low', label: 'Low' },
  { value: 'Medium', label: 'Medium' },
  { value: 'High', label: 'High' },
];

export function ResidentsStep({ w, next }: StepProps) {
  const [open, setOpen] = useState<string | null>(null);
  if (!w.site) return <p className={styles.note}>Create the home first (step 1).</p>;
  return (
    <div className={styles.task}>
      <p className={styles.stepEyebrow}>Step 5 of 7</p>
      <h2 className={styles.heading}>Residents and their care</h2>
      <p className={styles.lead}>
        For each apartment: who lives there and what their care plan says. A nurse can fill this in;
        it takes a minute per resident.
      </p>
      {w.act.error ? <p className={styles.error}>{w.act.error}</p> : null}
      {w.apartments.map((a) => (
        <ResidentCard
          key={a.id}
          w={w}
          a={a}
          open={open === a.id}
          onOpen={() => setOpen(open === a.id ? null : a.id)}
        />
      ))}
      <div className={styles.actions}>
        <button type="button" className={styles.primary} onClick={next}>
          On to your staff
          <Icon name="arrowRight" size={16} />
        </button>
      </div>
    </div>
  );
}

function ResidentCard({
  w,
  a,
  open,
  onOpen,
}: {
  w: Wizard;
  a: ApartmentView;
  open: boolean;
  onOpen: () => void;
}) {
  const r = a.resident;
  const entered = r ? carePlanEntered(r.id, w.commissioning) : [];
  return (
    <section className={styles.panel}>
      <div className={styles.panelHead}>
        <h3 className={styles.panelTitle}>{a.label}</h3>
        {r ? (
          <span className={styles.hint}>
            {entered.length === CARE_PLAN_ITEMS.length
              ? 'Care plan entered'
              : 'Care plan to finish'}
          </span>
        ) : null}
      </div>
      {r ? (
        <>
          <p className={styles.body}>
            <strong>{r.label}</strong> ·{' '}
            {r.usesWalkingAid ? 'uses a walking aid' : 'no walking aid'} · fall risk{' '}
            {r.fallRisk.toLowerCase()}
          </p>
          {open && w.clinical ? (
            <CarePlan w={w} r={r} onDone={onOpen} />
          ) : (
            <div className={styles.actions}>
              <span className={styles.muted}>
                {carePlanSummary(w, r) ?? 'No care plan entered yet.'}
              </span>
              {w.clinical ? (
                <button
                  type="button"
                  className={`${styles.secondary} ${styles.small}`}
                  onClick={onOpen}
                >
                  {entered.length ? 'Change the care plan' : 'Enter the care plan'}
                </button>
              ) : null}
            </div>
          )}
        </>
      ) : open && w.clinical ? (
        <Admit w={w} a={a} onDone={onOpen} />
      ) : (
        <div className={styles.actions}>
          <span className={styles.muted}>Nobody yet.</span>
          {w.clinical ? (
            <button
              type="button"
              className={`${styles.secondary} ${styles.small}`}
              onClick={onOpen}
            >
              <Icon name="plus" size={16} />
              Add the resident
            </button>
          ) : null}
        </div>
      )}
    </section>
  );
}

function Admit({ w, a, onDone }: { w: Wizard; a: ApartmentView; onDone: () => void }) {
  const [label, setLabel] = useState('');
  const [aid, setAid] = useState<boolean | null>(null);
  const [risk, setRisk] = useState<FallRisk | null>(null);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (aid === null || risk === null) return;
    const ok = await w.act.run(`/apartments/${a.id}/resident`, {
      label: label.trim(),
      usesWalkingAid: aid,
      fallRisk: risk,
    });
    if (ok) onDone();
  };
  return (
    <form className={styles.form} onSubmit={(e) => void submit(e)}>
      <label className={styles.field}>
        What do staff call them?
        <span className={styles.hint}>
          A first name or initials is enough. Vigil gives every resident a code name for everything
          else.
        </span>
        <input
          className={styles.input}
          value={label}
          onChange={(e) => setLabel(e.target.value)}
          maxLength={80}
          required
          autoFocus
        />
      </label>
      <div className={styles.field}>
        Do they use a walking aid (a frame or a stick)?
        <span className={styles.hint}>
          Vigil then makes sure it is within reach of the bed at night.
        </span>
        <Choices
          label="Walking aid"
          options={[
            { value: true, label: 'Yes' },
            { value: false, label: 'No' },
          ]}
          value={aid}
          onChange={setAid}
        />
      </div>
      <div className={styles.field}>
        Fall risk, from their care plan
        <Choices label="Fall risk" options={RISKS} value={risk} onChange={setRisk} />
      </div>
      <div className={styles.actions}>
        <button
          type="submit"
          className={styles.primary}
          disabled={w.act.busy || !label.trim() || aid === null || risk === null}
        >
          Save {label.trim() || 'the resident'}
        </button>
        <button type="button" className={styles.secondary} onClick={onDone}>
          Cancel
        </button>
      </div>
    </form>
  );
}
