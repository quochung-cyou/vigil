/**
 * "Exits confirmed" for an apartment whose map is confirmed (exits.ts,
 * vigil-cloud exits.rs): the commissioning record's doors out and
 * ground-floor bedroom windows, each confirmed or UNWATCHED, and the
 * installer's on-site check that records them. A window needs a secure
 * measure (ADO 3.7) or the exit zone that watches it, which is added to the
 * draft map before it is confirmed. The cloud checks the record against the
 * map's zones; a nurse's entry is signed off at once, a manager's waits for
 * a nurse.
 */
import { useState, type FormEvent } from 'react';
import type { ApartmentExits, ApartmentView, ExitWatch } from '@/data/contract';
import { Badge } from '@/ui/Badge';
import type { Wizard } from '../useWizard';
import { CheckedOnSite } from './CheckedOnSite';
import {
  draftsOf,
  exitsValue,
  SECURE_MEASURE_WORDS,
  SECURE_MEASURES,
  type WindowDraft,
} from './exits';
import styles from '../Wizard.module.css';

const STATUS_WORDS: Record<ApartmentExits['status'], string> = {
  Missing: 'Not checked yet: every door and window below is UNWATCHED.',
  Collected: 'Checked, awaiting a nurse’s sign-off: UNWATCHED until then.',
  SignedOff: 'Checked and signed off.',
};

function Watch({ watch }: { watch: ExitWatch }) {
  return watch === 'Confirmed' ? (
    <Badge tone="good" size="sm">
      Confirmed
    </Badge>
  ) : (
    <Badge tone="warning" size="sm">
      <span className={styles.unwatched}>UNWATCHED</span>
    </Badge>
  );
}

export function ExitsCheck({
  w,
  a,
  ex,
}: {
  w: Pick<Wizard, 'act' | 'clinical' | 'site'>;
  a: ApartmentView;
  ex: ApartmentExits;
}) {
  const doors = ex.zones.filter((z) => z.window === null);
  const [open, setOpen] = useState(ex.status === 'Missing');
  return (
    <section className={styles.panel} data-exits={a.id}>
      <div className={styles.panelHead}>
        <h3 className={styles.panelTitle}>The ways out of {a.label}</h3>
        {ex.version !== null ? <span className={styles.hint}>Map version {ex.version}</span> : null}
      </div>
      <p className={ex.status === 'SignedOff' ? styles.ok : styles.note}>
        {STATUS_WORDS[ex.status]}
      </p>
      <ul className={styles.checklist}>
        {doors.map((z) => (
          <li key={z.zoneId} data-door={z.zoneId}>
            <span className={styles.checkWhat}>
              <strong>Door out · {z.label}</strong>
              <span className={styles.checkWho}>
                {z.origin === 'Added'
                  ? 'added in the review'
                  : z.origin === 'Edited'
                    ? 'proposed by the map, shape corrected'
                    : 'proposed by the map'}
              </span>
            </span>{' '}
            <Watch watch={z.watch} />
          </li>
        ))}
        {ex.windows.map((win) => (
          <li key={win.name} data-window={win.name}>
            <span className={styles.checkWhat}>
              <strong>Window · {win.name}</strong>
              <span className={styles.checkWho}>
                {win.secureMeasure === 'NoSecureMeasure'
                  ? `No secure measure: watched by the exit zone ${ex.zones.find((z) => z.zoneId === win.exitZoneId)?.label ?? ''}`
                  : SECURE_MEASURE_WORDS[win.secureMeasure]}
              </span>
            </span>{' '}
            <Watch watch={win.watch} />
          </li>
        ))}
        {ex.windowsKnown ? null : (
          <li data-window="unknown">
            <span className={styles.checkWhat}>
              <strong>Ground-floor bedroom windows</strong>
              <span className={styles.checkWho}>Not listed yet.</span>
            </span>{' '}
            <Watch watch="Unwatched" />
          </li>
        )}
      </ul>
      {w.clinical && w.site ? (
        open ? (
          <ExitsForm w={w} a={a} ex={ex} onDone={() => setOpen(false)} />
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

function ExitsForm({
  w,
  a,
  ex,
  onDone,
}: {
  w: Pick<Wizard, 'act' | 'clinical' | 'site'>;
  a: ApartmentView;
  ex: ApartmentExits;
  onDone: () => void;
}) {
  const [windows, setWindows] = useState<WindowDraft[]>(() => draftsOf(ex));
  const [none, setNone] = useState(false);
  const [by, setBy] = useState('');
  const value = exitsValue(ex, windows, none, by);
  const set = (i: number, patch: Partial<WindowDraft>) =>
    setWindows((now) => now.map((x, j) => (j === i ? { ...x, ...patch } : x)));
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (typeof value === 'string' || !w.site) return;
    const ok = await w.act.run(`/sites/${w.site.id}/commissioning`, {
      category: 'ExitsConfirmed',
      scopeId: a.id,
      value: JSON.stringify(value),
    });
    if (ok) onDone();
  };
  return (
    <form className={styles.form} onSubmit={(e) => void save(e)} aria-label="Check the ways out">
      <h4 className={styles.panelTitle}>Check every way out, on site</h4>
      <p className={styles.body}>
        Every door out above is one of the map’s exit zones. Name each ground-floor bedroom window
        and what secures it (lockable louvred shutters, grilles or railings). A window with none
        needs its own exit zone, added to the map in the review before the map is confirmed.
      </p>
      {windows.map((win, i) => (
        <div className={styles.inputRow} key={i} data-window-row={i}>
          <label className={styles.field}>
            Window
            <input
              className={styles.input}
              value={win.name}
              maxLength={80}
              onChange={(e) => set(i, { name: e.target.value })}
            />
          </label>
          <label className={styles.field}>
            What secures it
            <select
              className={styles.input}
              value={win.measure ?? ''}
              onChange={(e) =>
                set(i, {
                  measure: SECURE_MEASURES.find((m) => m === e.target.value) ?? null,
                  zoneId: null,
                })
              }
            >
              <option value="">Choose…</option>
              {SECURE_MEASURES.map((m) => (
                <option key={m} value={m}>
                  {SECURE_MEASURE_WORDS[m]}
                </option>
              ))}
            </select>
          </label>
          {win.measure === 'NoSecureMeasure' ? (
            <label className={styles.field}>
              The exit zone that watches it
              <select
                className={styles.input}
                value={win.zoneId ?? ''}
                onChange={(e) => set(i, { zoneId: e.target.value || null })}
              >
                <option value="">Choose…</option>
                {ex.zones.map((z) => (
                  <option key={z.zoneId} value={z.zoneId}>
                    {z.label}
                  </option>
                ))}
              </select>
            </label>
          ) : null}
          <button
            type="button"
            className={`${styles.secondary} ${styles.small}`}
            onClick={() => setWindows((now) => now.filter((_, j) => j !== i))}
          >
            Remove
          </button>
        </div>
      ))}
      <div className={styles.actions}>
        <button
          type="button"
          className={`${styles.secondary} ${styles.small}`}
          disabled={none}
          onClick={() => setWindows((now) => [...now, { name: '', measure: null, zoneId: null }])}
        >
          Add a window
        </button>
        <label className={styles.toggle}>
          <input type="checkbox" checked={none} onChange={(e) => setNone(e.target.checked)} />
          This apartment has no ground-floor bedroom window
        </label>
      </div>
      <CheckedOnSite
        by={by}
        setBy={setBy}
        problem={typeof value === 'string' ? value : null}
        busy={w.act.busy}
      >
        Every door and window is checked
      </CheckedOnSite>
    </form>
  );
}
