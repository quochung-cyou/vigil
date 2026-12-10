/**
 * One resident's nights, as their room node reported them (vigil-insights
 * on the node: sleep timeline and night summary), and what the cloud
 * computes over them: the resident's common behaviours, and care-plan
 * suggestions (fall-risk level) a nurse applies or dismisses. Applying one
 * changes the care plan and is kept in the audit log.
 *
 * The header is the Resident page's chip (DAY), fed from the API; the
 * timeline is drawn with the shared chart parts. Nothing here is a
 * diagnosis; every value carries its provenance.
 */
import { useState } from 'react';
import { Link, useParams } from 'react-router';
import type {
  ApartmentTimeline,
  ResidentActivity,
  ResidentInsightsView,
  RiskSuggestion,
  SleepTimeline,
} from '@/data/contract';
import { XAxis } from '@/charts/Axes';
import { ChartFrame } from '@/charts/ChartFrame';
import { Legend, type LegendItem } from '@/charts/Legend';
import { linearScale } from '@/charts/scale';
import { clockTicks } from '@/charts/timeTicks';
import { activityWords, secondsSince, words } from '@/data/api/format';
import { stateAt } from '@/data/api/playback';
import { ApiError } from '@/data/api/source';
import { useOrg } from '@/data/api/useOrg';
import { invalidateAll, useResource } from '@/data/api/useResource';
import { formatClock, formatDuration } from '@/lib/format';
import { PageLayout } from '@/pages/PageLayout';
import { ResidentChip } from '@/pages/resident/ResidentHeader';
import { Badge } from '@/ui/Badge';
import { EmptyState } from '@/ui/EmptyState';
import { useElementSize } from '@/ui/hooks/useElementSize';
import { StatTile } from '@/ui/StatTile';
import styles from './Org.module.css';

/** Night window drawn: 19:00 to 07:00 the next morning, on the night clock (s after the evening's midnight). */
const WIN_START = 19 * 3600;
const WIN_END = 31 * 3600;

/** Fixed colour per activity (categorical, fixed order; the floor is a status). */
const ACTIVITY_FILL: Record<ResidentActivity, string> = {
  Asleep: 'var(--viz-series-1)',
  AwakeInBed: 'color-mix(in srgb, var(--viz-series-1) 45%, var(--viz-surface))',
  InBed: 'color-mix(in srgb, var(--viz-series-1) 65%, var(--viz-surface))',
  OnBedEdge: 'var(--accent-amber)',
  UpInRoom: 'var(--viz-series-2)',
  InBathroom: 'var(--viz-series-3)',
  OutOfRoom: 'color-mix(in srgb, var(--viz-series-2) 55%, var(--viz-surface))',
  NotObserved: 'color-mix(in srgb, var(--viz-grid) 55%, var(--viz-surface))',
  OnFloor: 'var(--status-critical)',
  NoData: 'var(--viz-grid)',
};
const LEGEND: LegendItem[] = (
  [
    'Asleep',
    'InBed',
    'AwakeInBed',
    'OnBedEdge',
    'UpInRoom',
    'InBathroom',
    'OutOfRoom',
    'NotObserved',
    'OnFloor',
    'NoData',
  ] as const
).map((a) => ({ label: activityWords(a), color: ACTIVITY_FILL[a], mark: 'rect' }));

const ROW_H = 20;
const ROW_GAP = 6;
const LABEL_W = 86;
const RIGHT = 8;

const clamp = (s: number) => Math.min(WIN_END, Math.max(WIN_START, s));

function Timelines({ timelines }: { timelines: readonly SleepTimeline[] }) {
  const [ref, { width }] = useElementSize<HTMLDivElement>();
  const x = linearScale([WIN_START, WIN_END], [LABEL_W, Math.max(LABEL_W + 1, width - RIGHT)]);
  const axisY = timelines.length * (ROW_H + ROW_GAP);
  const ticks = clockTicks([WIN_START, WIN_END], 0, Math.max(2, Math.floor((width - LABEL_W) / 78)));
  return (
    <ChartFrame
      title="Sleep timeline"
      subtitle="19:00 to 07:00, as the room node reported each night"
      legend={<Legend items={LEGEND} />}
      table={() => (
        <table className={styles.table}>
          <thead>
            <tr>
              <th>Night</th>
              <th>From</th>
              <th>To</th>
              <th>Activity</th>
            </tr>
          </thead>
          <tbody>
            {timelines.flatMap((tl) =>
              tl.segments.map((s) => (
                <tr key={`${tl.night}-${s.startS}`}>
                  <td>{tl.night}</td>
                  <td>{formatClock(s.startS, false)}</td>
                  <td>{formatClock(s.endS, false)}</td>
                  <td>{activityWords(s.activity)}</td>
                </tr>
              )),
            )}
          </tbody>
        </table>
      )}
    >
      <div ref={ref}>
        {width > 0 ? (
          <svg
            width={width}
            height={axisY + 24}
            role="img"
            aria-label="Sleep timeline per night, 19:00 to 07:00"
          >
            {timelines.map((tl, i) => {
              const y = i * (ROW_H + ROW_GAP);
              return (
                <g key={tl.night}>
                  <text
                    x={0}
                    y={y + ROW_H / 2}
                    dominantBaseline="middle"
                    fontSize={11}
                    fill="var(--ink-muted)"
                  >
                    {tl.night}
                  </text>
                  {tl.segments.map((s) => (
                    <rect
                      key={s.startS}
                      x={x(clamp(s.startS))}
                      y={y}
                      width={Math.max(1, x(clamp(s.endS)) - x(clamp(s.startS)) - 1)}
                      height={ROW_H}
                      rx={2}
                      fill={ACTIVITY_FILL[s.activity]}
                    >
                      <title>
                        {`${formatClock(s.startS, false)}–${formatClock(s.endS, false)} · ${activityWords(s.activity)}`}
                      </title>
                    </rect>
                  ))}
                </g>
              );
            })}
            <XAxis ticks={ticks} x={x} y0={axisY} x0={LABEL_W} x1={width - RIGHT} />
          </svg>
        ) : null}
      </div>
    </ChartFrame>
  );
}

function Suggestion({
  s,
  canDecide,
  onDecide,
}: {
  s: RiskSuggestion;
  canDecide: boolean;
  onDecide: (accept: boolean, note: string) => Promise<void>;
}) {
  const [note, setNote] = useState('');
  return (
    <article className={styles.card} data-tone={s.status === 'Pending' ? 'warning' : undefined}>
      <div className={styles.cardHead}>
        <strong>
          Fall risk {s.current} → {s.proposed}
        </strong>
        <Badge size="sm">{words(s.status)}</Badge>
      </div>
      <ul className={styles.list}>
        {s.reasons.map((r, i) => (
          <li key={i} className={styles.listItem}>
            <span>{r.text}</span>
            <span className={styles.time}>{r.evidence.map((e) => e.citation).join('; ')}</span>
          </li>
        ))}
      </ul>
      {s.reviewItems.length ? (
        <p className={styles.note}>Review in the falls assessment: {s.reviewItems.join('; ')}</p>
      ) : null}
      {s.status === 'Pending' && canDecide ? (
        <div className={styles.form}>
          <input
            className={styles.input}
            placeholder="Note for the care plan (optional)"
            value={note}
            onChange={(e) => setNote(e.target.value)}
          />
          <div className={styles.row}>
            <button
              className={styles.button}
              type="button"
              onClick={() => void onDecide(true, note)}
            >
              Apply
            </button>
            <button
              className={styles.ghost}
              type="button"
              onClick={() => void onDecide(false, note)}
            >
              Dismiss
            </button>
          </div>
        </div>
      ) : s.decidedBy ? (
        <span className={styles.time}>
          {words(s.status)} by {s.decidedBy}
        </span>
      ) : null}
      <span className={styles.time}>
        {s.provenance.kind} · {s.provenance.method}
      </span>
    </article>
  );
}

const clockOrDash = (s: number | null) => (s !== null ? formatClock(s, false) : '–');

export function InsightsPage() {
  const org = useOrg();
  const { resident = '' } = useParams();
  const t = `/api/v1/t/${org.slug}`;
  const ins = useResource<ResidentInsightsView>(
    org.source,
    `${t}/residents/${resident}/insights`,
    org.version,
  );
  const [error, setError] = useState<string | null>(null);
  const d = ins.data;
  const timeline = useResource<ApartmentTimeline>(
    org.source,
    d ? `${t}/apartments/${d.resident.apartmentId}` : null,
    org.version,
  );
  const canDecide = org.source.kind === 'live' && org.tenant?.role === 'Nurse';
  const decide = async (id: string, accept: boolean, note: string) => {
    setError(null);
    try {
      await org.source.post(`${t}/suggestions/${encodeURIComponent(id)}/decision`, {
        accept,
        note: note || null,
      });
      invalidateAll();
      ins.reload();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  const state = timeline.data ? stateAt(timeline.data.events, org.now) : null;
  if (!d && ins.error) {
    const missing = ins.error instanceof ApiError && ins.error.status === 404;
    return (
      <EmptyState
        icon="resident"
        title={missing ? 'No insights for this resident yet' : 'Insights are not available right now'}
        action={
          <Link className={styles.ghost} to={`/t/${org.slug}`}>
            Back to the organisation
          </Link>
        }
      >
        {missing
          ? 'Insights start once the resident’s room node has reported a full night: it sends each night’s sleep timeline and summary when the night ends.'
          : 'The service did not answer. The page tries again when the organisation’s data changes.'}
      </EmptyState>
    );
  }
  return (
    <PageLayout
      eyebrow={org.tenant?.name}
      heading={d ? `${d.resident.label} · insights` : 'Insights'}
      lead={
        d
          ? `Pseudonym ${d.resident.pseudonym} · ${d.nights.length} nights reported by the room node`
          : 'Loading…'
      }
      actions={
        d ? (
          <Link className={styles.ghost} to={`/t/${org.slug}/a/${d.resident.apartmentId}`}>
            Apartment
          </Link>
        ) : null
      }
    >
      {d ? (
        <ResidentChip
          name={d.resident.label}
          roomName={timeline.data?.apartment.label ?? ''}
          fallRisk={d.resident.fallRisk}
          usesWalkingAid={d.resident.usesWalkingAid}
          now={state ? { state: state.state, forS: secondsSince(state.at, org.now) } : null}
        />
      ) : null}
      {error ? <p className={styles.error}>{error}</p> : null}
      {d && d.nights.length === 0 ? (
        <p className={styles.note}>
          No nights reported yet. The room node sends each night&rsquo;s summary and sleep timeline
          when the night ends; the replayed Demo night has none.
        </p>
      ) : null}
      {d?.behaviour ? (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>
            Common behaviours over {d.behaviour.nights} nights
          </h3>
          <div className={styles.kpis}>
            {d.behaviour.stats.map((s) => (
              <StatTile
                key={s.metric}
                label={words(s.metric)}
                value={s.median.toFixed(1)}
                footnote={`mean ${s.mean.toFixed(1)} ± ${s.sd.toFixed(1)} · ${s.nights} nights`}
              />
            ))}
          </div>
          {d.behaviour.changes.length ? (
            <ul className={styles.list}>
              {d.behaviour.changes.map((c) => (
                <li key={c.metric} className={styles.listItem}>
                  <span>
                    {words(c.metric)} {c.rising ? 'rising' : 'falling'}: {c.recentMean.toFixed(1)}{' '}
                    over the last {c.recentNights} nights against {c.baselineMedian.toFixed(1)}
                  </span>
                  <span className={styles.time}>z {c.z.toFixed(1)}</span>
                </li>
              ))}
            </ul>
          ) : null}
        </section>
      ) : null}
      {d && d.timelines.length ? (
        <section className={styles.section}>
          <Timelines timelines={d.timelines} />
        </section>
      ) : null}
      {d && d.nights.length ? (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>Nights</h3>
          <table className={styles.table}>
            <thead>
              <tr>
                <th>Night</th>
                <th>Bed</th>
                <th>Asleep</th>
                <th>Up</th>
                <th>Total sleep</th>
                <th>Wake-ups</th>
                <th>Bed exits</th>
                <th>Bathroom</th>
              </tr>
            </thead>
            <tbody>
              {d.nights.map((n) => (
                <tr key={n.night}>
                  <td>{n.night}</td>
                  <td className={styles.time}>{clockOrDash(n.bedtimeS)}</td>
                  <td className={styles.time}>{clockOrDash(n.sleepOnsetS)}</td>
                  <td className={styles.time}>{clockOrDash(n.riseS)}</td>
                  <td className={styles.time}>{formatDuration(n.totalSleepS)}</td>
                  <td>{n.wakeUps}</td>
                  <td>{n.bedExits}</td>
                  <td>{n.bathroomVisits}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      ) : null}
      {d && d.suggestions.length ? (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>Care-plan suggestions</h3>
          <div className={styles.grid}>
            {d.suggestions.map((s) => (
              <Suggestion
                key={s.id}
                s={s}
                canDecide={canDecide}
                onDecide={(accept, note) => decide(s.id, accept, note)}
              />
            ))}
          </div>
        </section>
      ) : null}
    </PageLayout>
  );
}
