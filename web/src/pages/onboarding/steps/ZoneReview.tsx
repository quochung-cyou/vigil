/**
 * One draft map's care zones, reviewed one by one (zoneReview.ts, the
 * cloud's rule in vigil-cloud zones.rs): each starts undecided and is kept
 * or rejected, and the map can be confirmed only once every zone is
 * decided. Staff correct a zone's shape (`PATCH .../maps/{map}/zones/{zone}`)
 * and add one the map missed (`POST .../maps/{map}/zones`): a door out the
 * robot did not find, or a ground-floor bedroom window with no secure
 * measure. An added or reshaped zone needs its own decision too.
 */
import { useState, type FormEvent } from 'react';
import type { AddZoneRequest, ApartmentView, ZoneKind, ZoneView } from '@/data/contract';
import { words } from '@/data/api/format';
import type { Wizard } from '../useWizard';
import { mapProvenance } from './mapInView';
import { ADDABLE, kindWords, ZONE_WORDS } from './zoneWords';
import {
  confirmation,
  decide,
  parsePolygon,
  polygonText,
  undecided,
  type Decision,
  type Decisions,
} from './zoneReview';
import styles from '../Wizard.module.css';

function zoneWords(z: ZoneView): { name: string; why: string } {
  return kindWords(z.kind) ?? { name: z.label || words(z.kind), why: '' };
}

/** What ZoneReview needs of the wizard: who may act, and the one way to call the API. */
export type ReviewActions = Pick<Wizard, 'act' | 'clinical'>;

export function ZoneReview({ w, a }: { w: ReviewActions; a: ApartmentView }) {
  const map = a.draftMap;
  const zones = map?.zones ?? [];
  const [decisions, setDecisions] = useState<Decisions>(() => new Map());
  const left = undecided(zones, decisions).length;
  const body = confirmation(zones, decisions);
  const confirm = async () => {
    if (map && body) await w.act.run(`/maps/${map.id}/confirm`, body);
  };
  return (
    <section className={styles.panel}>
      <div className={styles.panelHead}>
        <h3 className={styles.panelTitle}>{a.label}</h3>
        {map ? <span className={styles.hint}>{mapProvenance(map)}</span> : null}
      </div>
      <p className={styles.body}>
        Look at each zone and keep it or reject it: none is kept until you say so. Correct a zone’s
        shape if it is wrong, and add any door out the map missed.
      </p>
      <p className={styles.hint} data-confirms="zones">
        Confirming signs off these zones only. The rooms and furniture the map records are signed
        off separately by the manager, and the robot’s care places are entered by staff, in the
        full checklist.
      </p>
      {zones.length === 0 ? (
        <p className={styles.muted}>The map proposes no care zones.</p>
      ) : (
        <ul className={styles.checklist}>
          {zones.map((z) => (
            <ZoneItem
              key={z.id}
              z={z}
              w={w}
              mapId={map?.id ?? ''}
              decision={decisions.get(z.id) ?? null}
              onDecide={(d) => setDecisions((now) => decide(now, z.id, d))}
            />
          ))}
        </ul>
      )}
      {w.clinical && map ? <AddZone w={w} mapId={map.id} /> : null}
      {w.clinical ? (
        <div className={styles.actions}>
          <button
            type="button"
            className={styles.primary}
            disabled={w.act.busy || body === null}
            onClick={() => void confirm()}
          >
            This map is right
          </button>
          <span className={styles.hint} data-undecided={left}>
            {left > 0
              ? `${left} of ${zones.length} zones still to keep or reject`
              : 'Every zone is decided.'}
          </span>
        </div>
      ) : (
        <p className={styles.note}>A manager or nurse confirms the map.</p>
      )}
    </section>
  );
}

function ZoneItem({
  z,
  w,
  mapId,
  decision,
  onDecide,
}: {
  z: ZoneView;
  w: ReviewActions;
  mapId: string;
  decision: Decision | null;
  onDecide: (d: Decision | null) => void;
}) {
  const zw = zoneWords(z);
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    const polygon = parsePolygon(text);
    if (typeof polygon === 'string') {
      setProblem(polygon);
      return;
    }
    setProblem(null);
    const ok = await w.act.run(`/maps/${mapId}/zones/${z.id}`, { polygon }, undefined, 'PATCH');
    if (ok) {
      setEditing(false);
      // A new shape is a new question: keep or reject it again.
      onDecide(null);
    }
  };
  const own = z.label && z.label !== words(z.kind) ? z.label : null;
  return (
    <li data-zone={z.id}>
      <span className={styles.checkWhat}>
        <strong>
          {zw.name}
          {own ? ` · ${own}` : ''}
        </strong>
        {zw.why ? <span className={styles.checkWho}>{zw.why}</span> : null}
      </span>
      <div className={styles.choices} role="radiogroup" aria-label={`${zw.name}: keep or reject`}>
        <label className={styles.toggle}>
          <input
            type="radio"
            name={`zone-${z.id}`}
            value="keep"
            checked={decision === 'keep'}
            disabled={!w.clinical}
            onChange={() => onDecide('keep')}
          />
          Keep it
        </label>
        <label className={styles.toggle}>
          <input
            type="radio"
            name={`zone-${z.id}`}
            value="reject"
            checked={decision === 'reject'}
            disabled={!w.clinical}
            onChange={() => onDecide('reject')}
          />
          It is wrong: reject it
        </label>
        {w.clinical ? (
          <button
            type="button"
            className={`${styles.secondary} ${styles.small}`}
            aria-expanded={editing}
            onClick={() => {
              setText(polygonText(z.polygon));
              setProblem(null);
              setEditing(!editing);
            }}
          >
            Correct its shape
          </button>
        ) : null}
      </div>
      {editing ? (
        <form className={styles.form} onSubmit={(e) => void save(e)}>
          <label className={styles.field}>
            Its corners, one “x, y” per line (metres, in the map)
            <textarea
              className={`${styles.input} ${styles.points}`}
              value={text}
              onChange={(e) => setText(e.target.value)}
              rows={5}
            />
          </label>
          {problem ? <p className={styles.error}>{problem}</p> : null}
          <div className={styles.actions}>
            <button type="submit" className={styles.primary} disabled={w.act.busy}>
              Save the shape
            </button>
          </div>
        </form>
      ) : null}
    </li>
  );
}

function AddZone({ w, mapId }: { w: ReviewActions; mapId: string }) {
  const [open, setOpen] = useState(false);
  const [kind, setKind] = useState<ZoneKind>('ApartmentExit');
  const [label, setLabel] = useState('');
  const [text, setText] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const add = async (e: FormEvent) => {
    e.preventDefault();
    const polygon = parsePolygon(text);
    if (typeof polygon === 'string') {
      setProblem(polygon);
      return;
    }
    setProblem(null);
    const body: AddZoneRequest = { kind, label: label.trim(), polygon };
    const ok = await w.act.run(`/maps/${mapId}/zones`, body);
    if (ok) {
      setOpen(false);
      setLabel('');
      setText('');
    }
  };
  if (!open) {
    return (
      <div className={styles.actions}>
        <button type="button" className={styles.secondary} onClick={() => setOpen(true)}>
          Add a zone the map missed
        </button>
        <span className={styles.hint}>
          A door out the robot did not find, or a ground-floor bedroom window with no secure
          measure.
        </span>
      </div>
    );
  }
  return (
    <form className={styles.form} onSubmit={(e) => void add(e)} aria-label="Add a zone">
      <h4 className={styles.panelTitle}>Add a zone the map missed</h4>
      <label className={styles.field}>
        What it is
        <select
          className={styles.input}
          value={kind}
          onChange={(e) => setKind(e.target.value as ZoneKind)}
        >
          {ADDABLE.map((k) => (
            <option key={k} value={k}>
              {ZONE_WORDS[k].name}
            </option>
          ))}
        </select>
      </label>
      <label className={styles.field}>
        What you call it
        <input
          className={styles.input}
          value={label}
          onChange={(e) => setLabel(e.target.value)}
          maxLength={80}
          placeholder="Patio door"
          required
        />
      </label>
      <label className={styles.field}>
        Its corners, one “x, y” per line (metres, in the map)
        <textarea
          className={`${styles.input} ${styles.points}`}
          value={text}
          onChange={(e) => setText(e.target.value)}
          rows={5}
        />
      </label>
      {problem ? <p className={styles.error}>{problem}</p> : null}
      <div className={styles.actions}>
        <button type="submit" className={styles.primary} disabled={w.act.busy || !label.trim()}>
          Add it
        </button>
        <button type="button" className={styles.secondary} onClick={() => setOpen(false)}>
          Cancel
        </button>
      </div>
    </form>
  );
}
