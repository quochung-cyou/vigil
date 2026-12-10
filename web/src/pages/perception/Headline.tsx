/**
 * The headline numbers: the shipped variant's care events on the simulated
 * scored episodes, and the product path's latency over the night on the host
 * CPU (not the room node's: no ARM or NPU measurement exists). Every
 * value is read from the scorer's report or the night's perception file.
 * The night's own state match is not shown here: the night is the rules'
 * development scenario in the training room (audit E-08). The latency tile
 * names what it times and where: inference + decoding per frame, one thread
 * on the CPU the scorer reports.
 */
import { formatNumber, formatPercent } from '@/lib/format';
import { StatTile } from '@/ui/StatTile';
import type { Headline as HeadlineData } from './perceptionView';
import styles from './perception.module.css';

export function Headline({ data, cpu }: { data: HeadlineData; cpu: string }) {
  const { variant: v, episodes, activityHours, latency, periodMs, overPeriod } = data;
  const perHour = activityHours > 0 ? v.falls.falseAlarms / activityHours : 0;
  return (
    <div className={styles.tiles} data-perception-headline>
      <StatTile
        size="lg"
        label="Falls with a floor reading"
        value={`${v.falls.detected}/${v.falls.falls}`}
        footnote={`${episodes} simulated episodes · model readings, not alarms`}
      />
      <StatTile
        size="lg"
        label="Bed exits read"
        value={`${v.events.bedExitsDetected}/${v.events.trueBedExits}`}
        footnote="same simulated episodes · model readings, not alarms"
      />
      <StatTile
        label="False floor readings"
        value={formatNumber(perHour, 1)}
        unit="per hour"
        footnote={`${v.falls.falseAlarms} in ${formatNumber(activityHours, 2)} h of simulated activity · other false readings: ${v.events.falseBedExits} bed exit · ${v.events.falseWithoutAid} 'without the aid'`}
      />
      <StatTile
        label="Floor state after"
        value={formatNumber(v.falls.medianTimeToDetectS, 2)}
        unit="s"
        footnote="median perceived-state onset, set by the confirmation rule; not timed to the alarm"
      />
      <StatTile
        label="State match"
        value={formatPercent(v.events.stateAgreement, 1)}
        footnote={`${v.events.stateFrames.toLocaleString('en-GB')} simulated episode frames`}
      />
      <StatTile
        label="Latency per frame"
        value={formatNumber(latency.p50, 0)}
        unit="ms p50"
        footnote={`inference + decoding, ${v.label}, 1 thread on ${cpu} · p95 ${formatNumber(latency.p95, 0)} · max ${formatNumber(latency.max, 0)} ms · ${formatPercent(overPeriod, 1)} over the ${formatNumber(periodMs, 0)} ms frame period`}
      />
    </div>
  );
}
