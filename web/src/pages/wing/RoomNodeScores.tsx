/**
 * How the room nodes scored on the simulated night, from the recording's
 * per-apartment summaries (vigil-wing's scoring): the home's totals in one
 * line, and room by room on request (true events detected, time to detect,
 * false alerts, breathing error). It compares the product with the
 * simulation's truth, so it sits with the building in 3D (the simulation
 * lens), never among the product's cards. The staff's response time is not
 * a room-node score: it is the simulated carers' design timing (audit C-09).
 */
import { useMemo } from 'react';
import type { WingRecording } from '@/data/contract';
import { detectionSummary, homeDetection, type DetectionSummary } from '@/data/home/wingDerive';
import { formatNumber } from '@/lib/format';
import styles from './wing.module.css';

const seconds = (s: number | null, digits: number) =>
  s === null ? '—' : `${formatNumber(s, digits)} s`;

/** The detections the scoring reports as early (N-61), or nothing: ", 1 early (7.9 s)". */
const earlyWords = (early: DetectionSummary['early']) =>
  early.length === 0
    ? ''
    : `, ${early.length} early (${early.map((e) => seconds(e.byS, 1)).join(', ')})`;

export function RoomNodeScores({ wing }: { wing: WingRecording }) {
  const home = useMemo(() => homeDetection(wing), [wing]);
  return (
    <details className={styles.scores}>
      <summary className={styles.scoresSummary}>
        Room nodes against the simulation: {home.detected}/{home.total} true events detected
        {earlyWords(home.early)}
        {home.medianLatencyS === null ? '' : ` (median ${seconds(home.medianLatencyS, 1)})`},{' '}
        {home.falseAlerts} false {home.falseAlerts === 1 ? 'alert' : 'alerts'}
      </summary>
      <table className={styles.scoresTable}>
        <thead>
          <tr>
            <th>Room</th>
            <th>Detected</th>
            <th>Time to detect</th>
            <th>False</th>
            <th>Breathing error</th>
          </tr>
        </thead>
        <tbody>
          {wing.summaries.map((s) => {
            const d = detectionSummary(s);
            const apt = wing.apartments.find((a) => a.id === s.apartmentId);
            return (
              <tr key={s.apartmentId} title={s.night}>
                <td>{apt?.name ?? s.apartmentId}</td>
                <td>{d.total ? `${d.detected}/${d.total}${earlyWords(d.early)}` : '—'}</td>
                <td>{seconds(d.medianLatencyS, 1)}</td>
                <td>{d.falseAlerts}</td>
                <td>
                  {s.breathingMeanAbsErrorBpm === null
                    ? '—'
                    : `${formatNumber(s.breathingMeanAbsErrorBpm, 2)} bpm`}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <p className={styles.scoresCaption}>
        From the recording: {wing.meta.postureSource}. Time to detect: true event → room-node alert
        (median). Early: a long-bathroom alert raised while the resident is in the bathroom, more
        than 5 s before the time limit; it counts as detected. Breathing error: on-device estimate
        vs the simulator&apos;s exact rate.
      </p>
    </details>
  );
}
