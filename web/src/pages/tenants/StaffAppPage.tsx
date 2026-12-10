/**
 * The staff app (phone first): the calls of every home in the organisation,
 * newest alarm first; a carer acknowledges, says they are with the
 * resident, and resolves. A fall is resolved only with the post-fall
 * checks (NICE QS86 statements 4–6), which the service enforces too.
 *
 * The same API serves the simulated carers of the Demo (vigil-cloud demo
 * replay) and real staff. The Demo itself is a finished, read-only night.
 */
import { useMemo, useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import type {
  AlarmView,
  MoveMethod,
  PostFallChecks,
  SiteView,
  StaffActionKind,
} from '@/data/contract';
import { EVENT_KIND_LABEL, severityTone } from '@/dashboard/alarms/severity';
import { clockAt, commandLine, secondsSince, stageWords } from '@/data/api/format';
import { SNAPSHOT_READ_ONLY, type ApiSource } from '@/data/api/source';
import { useOrg } from '@/data/api/useOrg';
import { invalidateAll, useResource } from '@/data/api/useResource';
import { formatDuration } from '@/lib/format';
import type { HomeModel } from '@/scene/tenant/careHomes';
import { Badge } from '@/ui/Badge';
import { needsPostFallChecks } from './postFall';
import { StaffPlan } from './site/StaffPlan';
import { useHomes } from './useHomes';
import styles from './Org.module.css';

const SEVERITY_ORDER = { Alarm: 0, Alert: 1, Info: 2 } as const;

const MOVES: { value: MoveMethod; label: string; withSigns: boolean }[] = [
  { value: 'Unaided', label: 'Got up unaided', withSigns: false },
  { value: 'StaffAssisted', label: 'Helped up by staff', withSigns: false },
  { value: 'LiftingEquipment', label: 'Lifting equipment (hoist, cushion)', withSigns: true },
  { value: 'FlatLifting', label: 'Flat lifting by emergency services', withSigns: true },
  { value: 'NotMoved', label: 'Not moved until medical help came', withSigns: true },
];

function PostFallForm({
  onSubmit,
  busy,
}: {
  onSubmit: (note: string, checks: PostFallChecks) => void;
  busy: boolean;
}) {
  const [fracture, setFracture] = useState<boolean | null>(null);
  const [spinal, setSpinal] = useState<boolean | null>(null);
  const [head, setHead] = useState(false);
  const [moved, setMoved] = useState<MoveMethod | null>(null);
  const [exam, setExam] = useState('');
  const [note, setNote] = useState('');
  const signs = fracture === true || spinal === true;
  const allowed = MOVES.filter((m) => !signs || m.withSigns);
  const complete =
    fracture !== null &&
    spinal !== null &&
    moved !== null &&
    allowed.some((m) => m.value === moved) &&
    exam.trim() &&
    note.trim();
  const yesNo = (value: boolean | null, set: (v: boolean) => void, name: string) => (
    <div className={styles.chips} role="radiogroup" aria-label={name}>
      {[false, true].map((v) => (
        <button
          key={String(v)}
          type="button"
          className={value === v ? styles.button : styles.ghost}
          aria-pressed={value === v}
          onClick={() => set(v)}
        >
          {v ? 'Yes' : 'No'}
        </button>
      ))}
    </div>
  );
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!complete || moved === null || fracture === null || spinal === null) return;
    onSubmit(note, {
      fractureSigns: fracture,
      spinalInjurySigns: spinal,
      moved,
      medicalExaminationBy: exam,
      headInjurySuspected: head,
    });
  };
  return (
    <form className={styles.form} onSubmit={submit}>
      <p className={styles.note}>Before moving the resident (NICE QS86, statement 4):</p>
      <label className={styles.field}>
        Signs or symptoms of a fracture?
        {yesNo(fracture, setFracture, 'Signs of fracture')}
      </label>
      <label className={styles.field}>
        Could the spine be injured?
        {yesNo(spinal, setSpinal, 'Possible spinal injury')}
      </label>
      <label className={styles.check}>
        <input type="checkbox" checked={head} onChange={(e) => setHead(e.target.checked)} /> The
        head may have been hit
      </label>
      <label className={styles.field}>
        How the resident was moved{' '}
        {signs ? '(with these signs: safe manual handling only, statement 5)' : ''}
        <select
          className={styles.input}
          value={moved ?? ''}
          onChange={(e) => setMoved((e.target.value || null) as MoveMethod | null)}
          required
        >
          <option value="">Choose…</option>
          {allowed.map((m) => (
            <option key={m.value} value={m.value}>
              {m.label}
            </option>
          ))}
        </select>
      </label>
      <label className={styles.field}>
        Medical examination by (statement 6)
        <input
          className={styles.input}
          value={exam}
          onChange={(e) => setExam(e.target.value)}
          placeholder="GP, nurse or paramedic, and when"
          required
        />
      </label>
      <label className={styles.field}>
        How the call ended
        <input
          className={styles.input}
          value={note}
          onChange={(e) => setNote(e.target.value)}
          placeholder="Resident back in bed, observations every 30 min"
          required
        />
      </label>
      <button className={styles.bigButton} type="submit" disabled={!complete || busy}>
        Resolve with post-fall checks
      </button>
    </form>
  );
}

/**
 * One step of a call: done (when, in the site's time), the action to take,
 * or, read-only, the step still to come. Never a faded button for a step
 * that simply cannot be taken here.
 */
function Step({
  label,
  done,
  doneAt,
  timeZone,
  writable,
  busy,
  onClick,
}: {
  label: string;
  done: string;
  doneAt: string | null;
  timeZone: string;
  writable: boolean;
  busy: boolean;
  onClick: () => void;
}) {
  if (doneAt) {
    return (
      <span className={styles.stepDone}>
        <Badge tone="good">
          {done} {clockAt(doneAt, timeZone)}
        </Badge>
      </span>
    );
  }
  if (!writable) return <span className={styles.stepNext}>{label}: not yet</span>;
  return (
    <button className={styles.bigButton} type="button" disabled={busy} onClick={onClick}>
      {label}
    </button>
  );
}

function CallCard({
  alarm,
  site,
  home,
  apartment,
  resident,
  tenant,
  now,
  writable,
  source,
}: {
  source: ApiSource;
  alarm: AlarmView;
  site: SiteView;
  home: HomeModel | null;
  apartment: string;
  resident: string;
  tenant: string;
  now: number;
  writable: boolean;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [resolving, setResolving] = useState(false);
  const [note, setNote] = useState('');
  const base = `/api/v1/t/${tenant}/alarms/${encodeURIComponent(alarm.id)}`;
  const act = async (path: string, body?: unknown) => {
    setBusy(true);
    setError(null);
    try {
      await source.post(`${base}/${path}`, body);
      invalidateAll();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  // The post-fall checks follow the episode's raises, not its headline (N-62).
  const fall = needsPostFallChecks(alarm);
  const open = alarm.resolvedAt === null;
  // An action is on its way while the room node has not answered its command.
  const sending = (action: StaffActionKind) =>
    alarm.commands.some((c) => c.action === action && c.outcome === null);
  const notices = alarm.commands.flatMap((c) => {
    const line = commandLine(c, now);
    return line ? [{ id: c.id, line }] : [];
  });
  return (
    <article
      className={styles.card}
      data-tone={open ? (alarm.severity === 'Alarm' ? 'critical' : 'warning') : undefined}
    >
      <div className={styles.cardHead}>
        <Badge tone={severityTone(alarm.severity)}>{EVENT_KIND_LABEL[alarm.headlineKind]}</Badge>
        <span className={styles.time}>
          {clockAt(alarm.raisedAt, site.timezone)} ·{' '}
          {open ? `${formatDuration(secondsSince(alarm.raisedAt, now))} ago` : 'resolved'}
        </span>
      </div>
      <div>
        <div className={styles.state}>{apartment}</div>
        <div className={styles.secondary}>
          {resident} · {site.name}
        </div>
      </div>
      {open && home ? (
        <StaffPlan
          home={home}
          apartmentId={alarm.apartmentId}
          tone={severityTone(alarm.severity)}
        />
      ) : null}
      <div className={styles.chips}>
        <Badge size="sm">{stageWords(alarm.stage)}</Badge>
        {alarm.acknowledgedBy ? <Badge size="sm">by {alarm.acknowledgedBy}</Badge> : null}
        {alarm.postFall ? (
          <Badge size="sm" tone="good">
            Post-fall checks{alarm.resolvedBy ? ` by ${alarm.resolvedBy}` : ''}
          </Badge>
        ) : null}
      </div>
      {notices.map((n) => (
        <p key={n.id} className={styles.note}>
          {n.line}
        </p>
      ))}
      {open ? (
        <>
          <div className={styles.actions}>
            <Step
              label="Acknowledge"
              done="Acknowledged"
              doneAt={alarm.acknowledgedAt}
              timeZone={site.timezone}
              writable={writable}
              busy={busy || sending('Acknowledge')}
              onClick={() => void act('ack')}
            />
            <Step
              label="I'm here"
              done="Arrived"
              doneAt={alarm.staffArrivedAt}
              timeZone={site.timezone}
              writable={writable}
              busy={busy || sending('Arrive')}
              onClick={() => void act('arrive')}
            />
            <Step
              label="Resolve"
              done="Resolved"
              doneAt={alarm.resolvedAt}
              timeZone={site.timezone}
              writable={writable}
              busy={busy || sending('Resolve')}
              onClick={() => setResolving(!resolving)}
            />
          </div>
          {!writable ? (
            <p className={styles.note}>
              A replay: these steps are what the night&rsquo;s carers did in the staff app. Sign in
              to an organisation to act on its calls.
            </p>
          ) : null}
          {resolving && writable ? (
            fall ? (
              <PostFallForm
                busy={busy}
                onSubmit={(n, checks) => void act('resolve', { note: n, postFall: checks })}
              />
            ) : (
              <form
                className={styles.form}
                onSubmit={(e) => {
                  e.preventDefault();
                  void act('resolve', { note, postFall: null });
                }}
              >
                <label className={styles.field}>
                  How the call ended
                  <input
                    className={styles.input}
                    value={note}
                    onChange={(e) => setNote(e.target.value)}
                    required
                  />
                </label>
                <button className={styles.bigButton} type="submit" disabled={busy || !note.trim()}>
                  Resolve
                </button>
              </form>
            )
          ) : null}
        </>
      ) : null}
      {error ? <p className={styles.error}>{error}</p> : null}
    </article>
  );
}

export function StaffAppPage() {
  const org = useOrg();
  const sites = useMemo(() => org.tenant?.sites ?? [], [org.tenant]);
  const homes = useHomes(org, sites);
  const homeOf = new Map(homes.map((h) => [h.siteId, h]));
  const writable =
    org.source.kind === 'live' && (org.tenant?.role === 'Nurse' || org.tenant?.role === 'Admin');
  return (
    <div className={styles.phone} data-page-ready={org.tenant ? 'true' : undefined}>
      <header className={styles.row}>
        <div>
          <span className={styles.muted}>{org.tenant?.name}</span>
          <h2 className={styles.cardTitle}>Calls</h2>
        </div>
        <Link className={styles.ghost} to={`/t/${org.slug}`}>
          Overview
        </Link>
      </header>
      {!writable ? (
        <p className={styles.note}>
          {org.source.kind === 'snapshot'
            ? SNAPSHOT_READ_ONLY
            : 'Sign in as care staff of this organisation to answer calls.'}
        </p>
      ) : null}
      {sites.map((s) => (
        <SiteCalls
          key={s.id}
          site={s}
          home={homeOf.get(s.id) ?? null}
          tenant={org.slug}
          version={org.version}
          now={org.now}
          writable={writable}
          source={org.source}
        />
      ))}
    </div>
  );
}

function SiteCalls({
  site,
  home,
  tenant,
  version,
  now,
  writable,
  source,
}: {
  site: SiteView;
  home: HomeModel | null;
  tenant: string;
  version: number;
  now: number;
  writable: boolean;
  source: ApiSource;
}) {
  const alarms = useResource<AlarmView[]>(
    source,
    `/api/v1/t/${tenant}/sites/${site.id}/alarms`,
    version,
  );
  const apts = new Map(site.units.flatMap((u) => u.apartments).map((a) => [a.id, a]));
  const list = [...(alarms.data ?? [])].sort(
    (a, b) =>
      Number(a.resolvedAt !== null) - Number(b.resolvedAt !== null) ||
      SEVERITY_ORDER[a.severity] - SEVERITY_ORDER[b.severity] ||
      Date.parse(b.raisedAt) - Date.parse(a.raisedAt),
  );
  return (
    <section className={styles.section}>
      <h3 className={styles.sectionTitle}>{site.name}</h3>
      {list.length === 0 ? <p className={styles.muted}>No calls tonight.</p> : null}
      {list.map((al) => {
        const apt = apts.get(al.apartmentId);
        return (
          <CallCard
            key={al.id}
            alarm={al}
            site={site}
            home={home}
            apartment={apt?.label ?? 'Apartment'}
            resident={apt?.resident?.label ?? ''}
            tenant={tenant}
            now={now}
            writable={writable}
            source={source}
          />
        );
      })}
    </section>
  );
}
