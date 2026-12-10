/**
 * "No step-downs in robot zones confirmed" for an apartment whose map is
 * confirmed (stepDowns.ts, vigil-cloud stepdowns.rs, ledger N-31): every room
 * of the confirmed map the robot drives, each confirmed or NOT CHECKED on the
 * commissioning record, and the installer's on-site check. A room is ticked
 * only once it is seen to have no step-down (stairs, a sunken floor, a
 * shower step); one that has one cannot be ticked, and the apartment cannot
 * go live with the robot. A manager's entry is signed off at once; a nurse's
 * waits for a manager.
 */
import { useState, type FormEvent } from 'react';
import type { ApartmentStepDowns, ApartmentView } from '@/data/contract';
import { Badge } from '@/ui/Badge';
import type { Wizard } from '../useWizard';
import { CheckedOnSite } from './CheckedOnSite';
import { NO_ROBOT_WITH_A_STEP_DOWN, stepDownsValue } from './stepDowns';
import styles from '../Wizard.module.css';

const STATUS_WORDS: Record<ApartmentStepDowns['status'], string> = {
  Missing: 'Not checked yet: no room below is confirmed free of step-downs.',
  Collected: 'Checked, awaiting a manager’s sign-off: not confirmed until then.',
  SignedOff: 'Checked and signed off.',
};

export function StepDownsCheck({
  w,
  a,
  sd,
}: {
  w: Pick<Wizard, 'act' | 'clinical' | 'site'>;
  a: ApartmentView;
  sd: ApartmentStepDowns;
}) {
  const [open, setOpen] = useState(sd.status === 'Missing');
  return (
    <section className={styles.panel} data-step-downs={a.id}>
      <div className={styles.panelHead}>
        <h3 className={styles.panelTitle}>No step-downs in robot zones confirmed: {a.label}</h3>
        {sd.version !== null ? <span className={styles.hint}>Map version {sd.version}</span> : null}
      </div>
      <p className={sd.status === 'SignedOff' ? styles.ok : styles.note}>
        {STATUS_WORDS[sd.status]}
      </p>
      <ul className={styles.checklist}>
        {sd.rooms.map((r) => (
          <li key={r.roomId} data-room={r.roomId}>
            <span className={styles.checkWhat}>
              <strong>{r.label}</strong>
            </span>{' '}
            {r.watch === 'Confirmed' ? (
              <Badge tone="good" size="sm">
                No step-down
              </Badge>
            ) : (
              <Badge tone="warning" size="sm">
                <span className={styles.unwatched}>NOT CHECKED</span>
              </Badge>
            )}
          </li>
        ))}
      </ul>
      {w.clinical && w.site ? (
        open ? (
          <StepDownsForm w={w} a={a} sd={sd} onDone={() => setOpen(false)} />
        ) : (
          <div className={styles.actions}>
            <button
              type="button"
              className={`${styles.secondary} ${styles.small}`}
              onClick={() => setOpen(true)}
            >
              Check again
            </button>
          </div>
        )
      ) : null}
    </section>
  );
}

function StepDownsForm({
  w,
  a,
  sd,
  onDone,
}: {
  w: Pick<Wizard, 'act' | 'clinical' | 'site'>;
  a: ApartmentView;
  sd: ApartmentStepDowns;
  onDone: () => void;
}) {
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set());
  const [thresholds, setThresholds] = useState(false);
  const [by, setBy] = useState('');
  const value = stepDownsValue(sd, ticked, thresholds, by);
  const tick = (id: string, on: boolean) =>
    setTicked((now) => {
      const next = new Set(now);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (typeof value === 'string' || !w.site) return;
    const ok = await w.act.run(`/sites/${w.site.id}/commissioning`, {
      category: 'StepDownsConfirmed',
      scopeId: a.id,
      value: JSON.stringify(value),
    });
    if (ok) onDone();
  };
  return (
    <form className={styles.form} onSubmit={(e) => void save(e)} aria-label="Check for step-downs">
      <h4 className={styles.panelTitle}>Check every room the robot drives, on site</h4>
      <p className={styles.body}>
        Tick a room only once you have seen it has no step-down: no stairs, no sunken floor, no
        shower step. {NO_ROBOT_WITH_A_STEP_DOWN}
      </p>
      {sd.rooms.map((r) => (
        <label className={styles.toggle} key={r.roomId}>
          <input
            type="checkbox"
            data-room-tick={r.roomId}
            checked={ticked.has(r.roomId)}
            onChange={(e) => tick(r.roomId, e.target.checked)}
          />
          {r.label} has no step-down
        </label>
      ))}
      <label className={styles.toggle}>
        <input
          type="checkbox"
          data-thresholds
          checked={thresholds}
          onChange={(e) => setThresholds(e.target.checked)}
        />
        Every threshold on the robot’s routes is removed (no ramps)
      </label>
      <CheckedOnSite
        by={by}
        setBy={setBy}
        problem={typeof value === 'string' ? value : null}
        busy={w.act.busy}
      >
        No step-downs in robot zones confirmed
      </CheckedOnSite>
    </form>
  );
}
