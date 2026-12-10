/**
 * The resident's day in a few numbers, from the day file's own summaries,
 * each tagged with where it comes from (audit A-08): the room node's
 * insights for sleep, walking and breathing; the staff app and the robot
 * for visits and help; "untagged" for files from before provenance.
 */
import type { DayRecording, ResidentDay } from '@/data/contract';
import { formatDuration, formatNumber, formatPercent } from '@/lib/format';
import { StaffTimingNote } from '@/dashboard/staff/StaffTimingNote';
import { Panel } from '@/ui/Panel';
import { StatTile } from '@/ui/StatTile';
import { medianArrivalS } from './daySummary';
import { ProvenanceTag } from './ProvenanceTag';
import styles from './DaySummaryPanel.module.css';

function hoursMinutes(seconds: number): string {
  const h = Math.floor(seconds / 3600);
  const m = Math.round((seconds % 3600) / 60);
  return `${h} h ${String(m).padStart(2, '0')}`;
}

export function DaySummaryPanel({ day, resident }: { day: DayRecording; resident: ResidentDay }) {
  const { sleep, mobility } = resident;
  const visits = day.visits.filter((v) => v.residentId === resident.info.id).length;
  const robotHelps = day.robot.filter(
    (a) =>
      a.residentId === resident.info.id && (a.mode === 'FetchingAid' || a.mode === 'Responding'),
  ).length;
  const insights = resident.provenance;
  const product = day.meta.provenance;
  const arrival = medianArrivalS(resident);
  return (
    <Panel title="Night and day">
      <div className={styles.tiles}>
        <StatTile
          label="Asleep"
          value={hoursMinutes(sleep.timeAsleepS)}
          footnote={
            <>
              {formatPercent(sleep.efficiency)} of time in bed
              <ProvenanceTag provenance={insights} />
            </>
          }
        />
        <StatTile
          label="Wake-ups"
          value={sleep.wakeUps}
          footnote={
            <>
              {sleep.bedExits} out of bed
              <ProvenanceTag provenance={insights} />
            </>
          }
        />
        <StatTile
          label="Walked"
          value={formatNumber(mobility.walkingDistanceM, 0)}
          unit="m"
          footnote={
            <>
              {formatDuration(mobility.walkingS)}
              <ProvenanceTag provenance={insights} />
            </>
          }
        />
        <StatTile
          label="Breathing"
          value={formatNumber(sleep.meanBreathingBpm, 1)}
          unit="/min"
          footnote={
            <>
              mean asleep, radar
              <ProvenanceTag provenance={insights} />
            </>
          }
        />
        <StatTile
          label="Staff visits"
          value={visits}
          footnote={<ProvenanceTag provenance={product} />}
        />
        <StatTile
          label="Robot helped"
          value={robotHelps}
          footnote={<ProvenanceTag provenance={product} />}
        />
        {arrival ? (
          <StatTile
            label="Carer arrived"
            value={formatDuration(arrival.seconds)}
            footnote={
              <>
                median of {arrival.answered} alerts
                <ProvenanceTag provenance={product} />
                <StaffTimingNote />
              </>
            }
          />
        ) : null}
      </div>
    </Panel>
  );
}
