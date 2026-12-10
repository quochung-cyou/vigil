/**
 * The product's side of the care-home page: a status card per apartment,
 * wing by wing (the resident's state and for how long, a carer present,
 * the open call), the staff calls with their response times, and the
 * breathing estimates of the selected apartment. Everything here is what
 * devices and staff reported, in the API shapes, as it stood at `at`.
 */
import { useMemo } from 'react';
import { Link } from 'react-router';
import { apartmentLinkProps } from '@/app/pagePrefetch';
import type { AlarmChange, DataCategory, SiteView } from '@/data/contract';
import { LineChart, type LineSeries } from '@/charts/LineChart';
import { ChartFrame } from '@/charts/ChartFrame';
import { extent, niceDomain } from '@/charts/scale';
import { clockTicks } from '@/charts/timeTicks';
import { EVENT_KIND_LABEL, severityTone } from '@/dashboard/alarms/severity';
import { StaffTimingNote } from '@/dashboard/staff/StaffTimingNote';
import { stateLabel, stateTone } from '@/dashboard/state/stateText';
import {
  activityTone,
  activityWords,
  apartmentStatusTone,
  apartmentStatusWords,
  clockAt,
  clockSecondsAt,
  secondsSince,
  stageWords,
} from '@/data/api/format';
import type { AlarmNow } from '@/data/api/playback';
import { formatDuration, formatNumber, formatRecordingClock } from '@/lib/format';
import { isActive } from '@/pages/onboarding/goLive';
import { Badge } from '@/ui/Badge';
import { StatTile } from '@/ui/StatTile';
import type { Tone } from '@/ui/status';
import type { ApartmentNow, SiteNow as SiteNowData } from './useSiteNow';
import styles from '../Org.module.css';

/** Open commissioning items, a retired category never among them (an older Demo snapshot lists one). */
function openItems(blockers: readonly DataCategory[]): number {
  return blockers.filter(isActive).length;
}

function carerPresent(a: ApartmentNow): boolean {
  return a.call?.now.stage === 'StaffPresent' || a.card?.carerPresent === true;
}

function cardTone(a: ApartmentNow): Tone | undefined {
  if (a.call) return severityTone(a.call.now.severity);
  const t = a.card ? activityTone(a.card.activity) : a.state ? stateTone(a.state.state) : null;
  return t === null || t === 'good' || t === 'neutral' ? undefined : t;
}

function callWords(c: AlarmChange): string {
  return `${EVENT_KIND_LABEL[c.headlineKind]} · ${stageWords(c.stage)}`;
}

function StatusCard({
  a,
  at,
  tenant,
  timeZone,
  selected,
  onSelect,
}: {
  a: ApartmentNow;
  at: number;
  tenant: string;
  timeZone: string;
  selected: boolean;
  onSelect: () => void;
}) {
  const state = a.card
    ? activityWords(a.card.activity)
    : a.state
      ? stateLabel(a.state.state)
      : a.apartment.resident
        ? 'No state reported yet'
        : 'No resident';
  const forHow = !a.card && a.state ? formatDuration(secondsSince(a.state.at, at)) : null;
  return (
    <div className={styles.card} data-tone={cardTone(a)} data-selected={selected || undefined}>
      <button type="button" className={styles.cardHead} aria-pressed={selected} onClick={onSelect}>
        <strong>{a.apartment.label}</strong>
        <span className={styles.muted}>{a.apartment.resident?.label ?? ''}</span>
      </button>
      <div className={styles.stateLine}>
        <span className={styles.state}>{state}</span>
        {forHow ? <span className={styles.since}>{forHow}</span> : null}
      </div>
      <div className={styles.chips}>
        {a.call ? (
          <Badge size="sm" tone={severityTone(a.call.now.severity)}>
            {callWords(a.call.now)}
          </Badge>
        ) : null}
        {carerPresent(a) ? (
          <Badge size="sm" tone="good">
            Carer present
          </Badge>
        ) : null}
        {a.apartment.status !== 'Live' ? (
          <Badge size="sm" tone={apartmentStatusTone(a.apartment.status)}>
            {apartmentStatusWords(a.apartment.status)}
            {openItems(a.apartment.blockers) ? ` · ${openItems(a.apartment.blockers)} open` : ''}
          </Badge>
        ) : null}
      </div>
      <span className={styles.time}>
        {a.state ? `reported ${clockAt(a.state.at, timeZone)} by the room node · ` : ''}
        <Link
          to={`/t/${tenant}/a/${a.apartment.id}`}
          {...apartmentLinkProps(`/t/${tenant}/a/${a.apartment.id}`, a.apartment.siteModelId)}
        >
          Twin
        </Link>
      </span>
    </div>
  );
}

/** The site at a glance: residents, open calls, carers with a resident, devices online. */
export function SiteCounts({ site, now }: { site: SiteView; now: SiteNowData }) {
  const all = now.units.flatMap((u) => u.apartments);
  const open = all.filter((a) => a.call !== null).length;
  const carers = all.filter(carerPresent).length;
  return (
    <div className={styles.kpis}>
      <StatTile label="Residents" value={site.counts.residents} />
      <StatTile label="Open calls" value={open} />
      <StatTile label="Carer with a resident" value={carers} />
      <StatTile
        label="Devices online"
        value={`${site.counts.devicesOnline}/${site.counts.devices}`}
        footnote="now"
      />
    </div>
  );
}

export function StatusCards({
  now,
  at,
  tenant,
  timeZone,
  selected,
  onSelect,
}: {
  now: SiteNowData;
  at: number;
  tenant: string;
  timeZone: string;
  selected: string | null;
  onSelect: (apartmentId: string) => void;
}) {
  return (
    <>
      {now.units.map((u) => (
        <section key={u.id} className={styles.section}>
          <h3 className={styles.sectionTitle}>{u.name}</h3>
          <div className={styles.grid}>
            {u.apartments.map((a) => (
              <StatusCard
                key={a.apartment.id}
                a={a}
                at={at}
                tenant={tenant}
                timeZone={timeZone}
                selected={a.apartment.id === selected}
                onSelect={() => onSelect(a.apartment.id)}
              />
            ))}
          </div>
        </section>
      ))}
    </>
  );
}

function responseS(c: AlarmNow, at: number): number | null {
  const arrived = c.alarm.staffArrivedAt;
  if (!arrived || Date.parse(arrived) > at) return null;
  return secondsSince(c.alarm.raisedAt, Date.parse(arrived));
}

/**
 * Every call raised by `at`: what, where, where it stands, and the response
 * time once staff arrived. The Demo's carers are the simulation's, so there
 * each time carries the timing note (audit C-09).
 */
export function StaffCalls({
  calls,
  labels,
  at,
  timeZone,
  simulatedCarers,
}: {
  calls: readonly AlarmNow[];
  labels: ReadonlyMap<string, string>;
  at: number;
  timeZone: string;
  simulatedCarers: boolean;
}) {
  if (calls.length === 0) return <p className={styles.muted}>No calls yet.</p>;
  return (
    <ul className={styles.list}>
      {calls.map((c) => {
        const response = responseS(c, at);
        const by =
          c.alarm.acknowledgedAt && Date.parse(c.alarm.acknowledgedAt) <= at
            ? c.alarm.acknowledgedBy
            : null;
        return (
          <li key={c.alarm.id} className={styles.listItem} data-tone={severityTone(c.now.severity)}>
            <span>
              <Badge size="sm" tone={severityTone(c.now.severity)}>
                {EVENT_KIND_LABEL[c.now.headlineKind]}
              </Badge>{' '}
              {labels.get(c.alarm.apartmentId) ?? ''} · {stageWords(c.now.stage)}
              {by ? ` · ${by}` : ''}
            </span>
            <span className={styles.time}>
              {response !== null
                ? `staff in ${formatDuration(response)}`
                : `raised ${clockAt(c.alarm.raisedAt, timeZone)}`}
              {response !== null && simulatedCarers ? <StaffTimingNote /> : null}
            </span>
          </li>
        );
      })}
    </ul>
  );
}

/**
 * The selected apartment's breathing rate as the device computed it, on the
 * night's axis (`x0` + seconds), up to `at`. Only estimates leave the device.
 */
export function BreathingCard({
  a,
  x0,
  spanS,
  at,
  timeZone,
  onPick,
}: {
  a: ApartmentNow;
  x0: number;
  spanS: number;
  at: number;
  timeZone: string;
  onPick?: (x: number) => void;
}) {
  const startClockS = clockSecondsAt(x0, timeZone);
  const all = useMemo(
    () => a.breathing.map((p) => ({ x: (Date.parse(p.at) - x0) / 1000, y: p.rateBpm })),
    [a.breathing, x0],
  );
  const shown = all.slice(0, a.breathingSoFar);
  const yDomain = useMemo(() => {
    const e = extent(all.map((p) => p.y)) ?? [10, 20];
    return niceDomain(e[0], e[1], 4, 0.1);
  }, [all]);
  const series: LineSeries[] = [
    { id: 'estimate', label: 'Device estimate', slot: 1, points: shown, showPoints: true },
  ];
  const latest = a.breathing[a.breathingSoFar - 1];
  return (
    <ChartFrame
      title={`Breathing · ${a.apartment.label}`}
      subtitle={
        latest
          ? `${formatNumber(latest.rateBpm, 1)} breaths/min, computed on the device`
          : 'No estimate yet'
      }
      table={() => (
        <table className={styles.table}>
          <thead>
            <tr>
              <th>Time</th>
              <th>Breaths/min</th>
              <th>Device</th>
            </tr>
          </thead>
          <tbody>
            {a.breathing.slice(0, a.breathingSoFar).map((p) => (
              <tr key={`${p.source}-${p.at}`}>
                <td>{clockAt(p.at, timeZone)}</td>
                <td>{formatNumber(p.rateBpm, 1)}</td>
                <td>{p.source}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    >
      <LineChart
        series={series}
        xDomain={[0, spanS]}
        yDomain={yDomain}
        height={150}
        xTicks={(domain, w) => clockTicks(domain, startClockS, Math.max(2, Math.floor(w / 78)))}
        formatX={(x) => formatRecordingClock(startClockS, x, false)}
        formatY={(y) => formatNumber(y, Number.isInteger(y) ? 0 : 1)}
        maxGap={60}
        endLabelId="estimate"
        playheadX={(at - x0) / 1000}
        onPick={onPick}
        ariaLabel={`Breathing rate of ${a.apartment.label}, as the device estimated it`}
      />
    </ChartFrame>
  );
}
