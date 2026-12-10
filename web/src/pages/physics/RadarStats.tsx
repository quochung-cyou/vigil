import type { BreathingSample, PersonState } from '@/data/contract';
import { sourceLabel } from '@/dashboard/alarms/severity';
import { stateLabel } from '@/dashboard/state/stateText';
import { formatNumber, formatRecordingClock, formatSigned } from '@/lib/format';
import { StatTile } from '@/ui/StatTile';
import { summariseSources } from './radarSources';
import styles from './PhysicsPanels.module.css';

export interface RadarStatsProps {
  samples: readonly BreathingSample[];
  /** The resident's simulator state at a time (explains outliers). */
  stateAt: (t: number) => PersonState | null;
  startClockS: number;
}

/**
 * Accuracy of each radar against the simulator's breathing, never pooled:
 * the ceiling unit and the robot's head radar differ in distance, antenna
 * and geometry (ledger D-16). The SNR is the radar equation at the true
 * chest (simulator truth), not a measurement (D-18).
 */
export function RadarStats({ samples, stateAt, startClockS }: RadarStatsProps) {
  const sources = summariseSources(samples, stateAt);
  if (sources.length === 0)
    return <p className={styles.empty}>No breathing estimates in this recording.</p>;
  return (
    <div className={styles.sources}>
      {sources.map(({ source, stats, outliers }) => (
        <section key={source} className={styles.source} aria-label={sourceLabel(source)}>
          <h4 className={styles.sourceTitle}>
            {sourceLabel(source)}{' '}
            <span className={styles.sourceCount}>{stats.count} estimates</span>
          </h4>
          <div className={styles.tiles}>
            <StatTile
              label="Mean error"
              value={formatNumber(stats.meanAbsErrorBpm, 2)}
              unit="/min"
            />
            <StatTile label="Bias" value={formatSigned(stats.biasBpm, 2)} unit="/min" />
            <StatTile label="RMS error" value={formatNumber(stats.rmseBpm, 2)} unit="/min" />
            <StatTile
              label="Chest SNR"
              value={formatNumber(stats.meanSnrDb, 1)}
              unit="dB"
              footnote="radar equation, simulator truth"
            />
          </div>
          {outliers.length ? (
            <ul className={styles.outliers}>
              {outliers.map((o) => (
                <li key={o.t}>
                  {formatRecordingClock(startClockS, o.t)}: {formatNumber(o.rateBpm, 1)} vs{' '}
                  {formatNumber(o.truthBpm, 1)} /min ({formatSigned(o.errorBpm, 1)}), SNR{' '}
                  {formatNumber(o.snrDb, 1)} dB
                  {o.state ? `, resident ${stateLabel(o.state).toLowerCase()}` : ''}
                </li>
              ))}
            </ul>
          ) : null}
        </section>
      ))}
      <p className={styles.footnote}>
        Error = estimate − the simulator&apos;s breathing over the same window.
      </p>
    </div>
  );
}
