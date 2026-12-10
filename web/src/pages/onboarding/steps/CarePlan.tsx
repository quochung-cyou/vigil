/**
 * One resident's care plan and consent, entered by staff in plain words,
 * saved as the care-plan items the product already keeps (vigil-cloud
 * commissioning.rs): AlarmThresholds (the night window from bedtime and
 * waking, the bathroom time, the apartment-door alert and wander risk,
 * whether getting out of bed at night calls staff; the rest stay
 * vigil_care's defaults) and Consent. A nurse's entry is signed
 * off as it is saved; a manager's waits for a nurse to sign it.
 */
import { useState, type FormEvent } from 'react';
import type { AlarmThresholdsValue, ConsentValue, ResidentView } from '@/data/contract';
import { CARE_PLAN_DELIVERY, itemOf, signedWords, valueOf } from '../carePlanItems';
import { Choices } from '../Choices';
import type { Wizard } from '../useWizard';
import styles from '../Wizard.module.css';

/** Bathroom visits that call staff after this long, minutes: the choices offered [D]. */
const BATHROOM_MIN = [10, 15, 20, 30] as const;

export function CarePlan({ w, r, onDone }: { w: Wizard; r: ResidentView; onDone: () => void }) {
  const planItem = itemOf(w, 'AlarmThresholds', r.id);
  const consentItem = itemOf(w, 'Consent', r.id);
  const plan = valueOf<AlarmThresholdsValue>(planItem);
  const consent = valueOf<ConsentValue>(consentItem);
  const [bed, setBed] = useState(plan?.nightStart ?? '');
  const [wake, setWake] = useState(plan?.nightEnd ?? '');
  const [bath, setBath] = useState<string | null>(plan ? String(plan.longBathroomMin) : null);
  const [door, setDoor] = useState<boolean | null>(plan?.apartmentDoorAlert ?? null);
  const [wander, setWander] = useState<boolean>(plan?.wanderRisk ?? false);
  // A plan saved before the question was asked has no answer: the nurse gives one.
  const [bedExit, setBedExit] = useState<boolean | null>(plan?.bedExitCallAtNight ?? null);
  const [ref, setRef] = useState(plan?.carePlanRef ?? '');
  const [monitor, setMonitor] = useState<boolean | null>(consent?.careMonitoring ?? null);
  const [video, setVideo] = useState<boolean | null>(consent?.emergencyVideo ?? null);
  const [improve, setImprove] = useState<boolean | null>(consent?.productImprovement ?? null);
  const [givenBy, setGivenBy] = useState(consent?.givenBy ?? '');
  const [doc, setDoc] = useState(consent?.documentRef ?? '');
  const site = w.site;
  const complete =
    bed &&
    wake &&
    bath !== null &&
    door !== null &&
    bedExit !== null &&
    ref.trim() &&
    monitor !== null &&
    video !== null &&
    improve !== null &&
    givenBy.trim() &&
    doc.trim();
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!site || !complete) return;
    const thresholds: AlarmThresholdsValue = {
      nightStart: bed,
      nightEnd: wake,
      // null: vigil_care's own defaults (how long a change must hold, the 1 m aid reach, the door wait).
      debounceS: null,
      aidReachM: null,
      longBathroomMin: Number(bath),
      carePlanRef: ref.trim(),
      wanderRisk: door ? wander : false,
      bedExitCallAtNight: bedExit,
      apartmentDoorAlert: door,
      exitDwellS: null,
    };
    const consentValue: ConsentValue = {
      careMonitoring: monitor,
      emergencyVideo: video,
      productImprovement: improve,
      givenBy: givenBy.trim(),
      documentRef: doc.trim(),
    };
    const at = `/sites/${site.id}/commissioning`;
    const a = await w.act.run(at, {
      category: 'AlarmThresholds',
      scopeId: r.id,
      value: JSON.stringify(thresholds),
    });
    if (!a) return;
    const b = await w.act.run(at, {
      category: 'Consent',
      scopeId: r.id,
      value: JSON.stringify(consentValue),
    });
    if (b) onDone();
  };
  const yesNo = [
    { value: true, label: 'Yes' },
    { value: false, label: 'No' },
  ];
  return (
    <form className={styles.form} onSubmit={(e) => void save(e)}>
      <h4 className={styles.panelTitle}>{r.label}’s care plan</h4>
      <p className={styles.muted}>
        Always on: falls, getting out of bed at night
        {r.usesWalkingAid ? ', and the walking aid out of reach of the bed at night' : ''}.
      </p>
      <div className={styles.inputRow}>
        <label className={styles.field}>
          Usually goes to bed at
          <input
            className={styles.input}
            type="time"
            value={bed}
            onChange={(e) => setBed(e.target.value)}
            required
          />
        </label>
        <label className={styles.field}>
          Usually gets up at
          <input
            className={styles.input}
            type="time"
            value={wake}
            onChange={(e) => setWake(e.target.value)}
            required
          />
        </label>
      </div>
      <span className={styles.hint}>Vigil’s night rules run between these two times.</span>
      <div className={styles.field}>
        Call staff when a bathroom visit lasts longer than
        <Choices
          label="Long bathroom visit"
          options={BATHROOM_MIN.map((m) => ({ value: String(m), label: `${m} min` }))}
          value={bath}
          onChange={setBath}
        />
      </div>
      <div className={styles.field}>
        Call staff when they leave the apartment at night?
        <Choices
          id="door-rule"
          label="Leaving the apartment at night"
          options={yesNo}
          value={door}
          onChange={setDoor}
        />
      </div>
      {door ? (
        <label className={styles.toggle}>
          <input type="checkbox" checked={wander} onChange={(e) => setWander(e.target.checked)} />
          They may wander: leaving at night is urgent
        </label>
      ) : null}
      <div className={styles.field}>
        Call staff when they get out of bed at night?
        <span className={styles.hint}>
          Yes if their falls assessment says a carer should come when they get up at night. If not,
          getting up is still recorded; staff are called only for what the home’s call rules list.
        </span>
        <Choices
          label="Out of bed at night"
          options={yesNo}
          value={bedExit}
          onChange={setBedExit}
        />
      </div>
      <label className={styles.field}>
        Which care plan is this from?
        <span className={styles.hint}>The name or date of their written care plan.</span>
        <input
          className={styles.input}
          value={ref}
          onChange={(e) => setRef(e.target.value)}
          maxLength={200}
          required
        />
      </label>
      <h4 className={styles.panelTitle}>Consent</h4>
      <div className={styles.field}>
        Have they agreed to Vigil watching over them (falls, getting up, breathing)?
        <Choices label="Care monitoring" options={yesNo} value={monitor} onChange={setMonitor} />
      </div>
      <div className={styles.field}>
        May the robot’s camera turn on in an emergency?
        <span className={styles.hint}>No images or video ever go to Vigil Cloud.</span>
        <Choices label="Camera in an emergency" options={yesNo} value={video} onChange={setVideo} />
      </div>
      <div className={styles.field}>
        May data without their name help improve Vigil?
        <Choices
          label="Product improvement"
          options={yesNo}
          value={improve}
          onChange={setImprove}
        />
      </div>
      <div className={styles.inputRow}>
        <label className={styles.field}>
          Who gave consent
          <span className={styles.hint}>The resident, or their representative’s name</span>
          <input
            className={styles.input}
            value={givenBy}
            onChange={(e) => setGivenBy(e.target.value)}
            maxLength={200}
            required
          />
        </label>
        <label className={styles.field}>
          The signed form
          <span className={styles.hint}>Its number or where it is filed</span>
          <input
            className={styles.input}
            value={doc}
            onChange={(e) => setDoc(e.target.value)}
            maxLength={200}
            required
          />
        </label>
      </div>
      <p className={styles.muted}>
        Care plan: {signedWords(planItem)} · consent: {signedWords(consentItem)}.
      </p>
      {planItem ? <p className={styles.note}>{CARE_PLAN_DELIVERY}</p> : null}
      <div className={styles.actions}>
        <button type="submit" className={styles.primary} disabled={w.act.busy || !complete}>
          Save {r.label}’s care plan
        </button>
        <button type="button" className={styles.secondary} onClick={onDone}>
          Cancel
        </button>
      </div>
    </form>
  );
}
