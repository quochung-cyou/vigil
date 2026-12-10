/**
 * The E-Call pendant's delivery table beside its reach map: what the coverage scored (receivers,
 * points, the criterion, both door states and both polarisations, the solver's convergence),
 * then per pendant height the share delivered, the worst 1% received and its margin, at the
 * compliant power with the largest body loss swept. Every number is ecall_coverage.json's.
 */
import { deliveryTable, hardestCoverage, type EcallCoverage } from '@/data/devices/devicesEvidence';
import { formatNumber } from '@/lib/format';
import styles from '../system.module.css';
import own from './devices.module.css';
import {
  antennaText,
  convergenceText,
  criterionText,
  dbm,
  deliveryCaption,
  doorsText,
  metres,
  receiversText,
  share,
} from './ecallReachText';

export interface EcallDeliveryProps {
  coverage: EcallCoverage;
  /** The interior-door states the maps were solved for (the field's `interiorDoors.sets`). */
  doors: readonly string[];
}

export function EcallDelivery({ coverage, doors }: EcallDeliveryProps) {
  const hard = hardestCoverage(coverage);
  const table = deliveryTable(coverage);
  return (
    <div className={own.view}>
      <dl className={styles.facts}>
        <dt>Receivers</dt>
        <dd>{receiversText(coverage)}</dd>
        <dt>Points scored</dt>
        <dd>
          {hard ? hard.points.toLocaleString('en-GB') : '—'} per height, in every apartment room
        </dd>
        <dt>Criterion</dt>
        <dd>{criterionText(coverage)}</dd>
        <dt>Interior doors</dt>
        <dd>{doorsText(coverage, doors)}</dd>
        <dt>Receiver antenna</dt>
        <dd>{antennaText(coverage)}</dd>
        <dt>Channel solver converged</dt>
        <dd>{convergenceText(coverage)}</dd>
      </dl>
      <table className={styles.table}>
        <thead>
          <tr>
            <th>Pendant height</th>
            <th>Delivered</th>
            <th>Worst 1% received</th>
            <th>Margin</th>
          </tr>
        </thead>
        <tbody>
          {table.rows.map((r) => (
            <tr key={r.heightM}>
              <td>{metres(r.heightM)}</td>
              <td>{share(r.delivered)}</td>
              <td>{dbm(r.ownRcuRxP1Dbm)}</td>
              <td>{formatNumber(r.marginDb, 0)} dB</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className={styles.caption}>{deliveryCaption(coverage, table)}</p>
    </div>
  );
}
