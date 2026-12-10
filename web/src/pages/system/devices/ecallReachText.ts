/**
 * The words of the E-Call reach view and its delivery table, built from the published files
 * (public/devices/ecall_field.json and ecall_coverage.json) so that every number the page
 * states is the data's. Pure: tested without a browser (ecallReach.test.ts).
 */
import {
  axisText,
  type DeliveryRow,
  type EcallCoverage,
  type EcallField,
  type EcallFieldMeta,
} from '@/data/devices/devicesEvidence';
import { formatNumber, formatPercent, formatSigned } from '@/lib/format';

/** What a pendant at each scored height is worn by (ecall_coverage.md's heights). */
const HEIGHT_WORDS: Record<number, string> = {
  0.15: 'On the floor',
  0.6: 'In bed',
  1.2: 'Standing',
};

/** A height's name on the selector; a height without one is its metres. */
export function heightLabel(heightM: number): string {
  return HEIGHT_WORDS[heightM] ?? metres(heightM);
}

export const metres = (m: number): string => `${formatNumber(m, 2)} m`;
export const dbm = (v: number): string => `${formatSigned(v, 1)} dBm`;
/** A share: whole when it is all, else to two places. */
export const share = (f: number): string => formatPercent(f, f === 1 ? 0 : 2);

/** A list in words: "open and closed", "a, b and c". */
export function inWords(items: readonly string[]): string {
  if (items.length <= 1) return items.join('');
  return `${items.slice(0, -1).join(', ')} and ${items[items.length - 1]}`;
}

/** A receiver by its apartment, as the hover names it: "apt-3" is apartment 3. */
export function receiverName(apartment: string): string {
  const n = /^apt-(\d+)$/.exec(apartment)?.[1];
  return n ? `apartment ${n}` : apartment;
}

/** The weakest cell's margin at one height, dB above sensitivity (NaN cells left out). */
export function weakestMargin(field: EcallField, heightIndex: number): number {
  let m = Infinity;
  for (const v of field.marginDb[heightIndex] ?? []) if (!Number.isNaN(v) && v < m) m = v;
  return m;
}

/** The colour key's title. */
export function legendTitle(meta: EcallFieldMeta): string {
  return `dB above the receiver's sensitivity (${formatSigned(meta.txDbm, 0)} dBm pendant)`;
}

/** What the map shows and how each cell is reduced, from the field's own metadata. */
export function reachCaption(meta: EcallFieldMeta, wallCutM: number): string {
  const mhz = formatNumber(meta.frequencyHz / 1e6, 3);
  const cellCm = formatNumber(meta.dxM * 100, 0);
  return (
    `Full-wave FDTD of the wing at ${mhz} MHz with ITU-R P.2040-4 walls. Each ${cellCm} cm cell ` +
    `shows the best of the ${meta.receivers.length} receivers (amber pins, drawn larger than ` +
    `life), each at the worse of its vertical and cross-polar (${axisText(meta.crossPolarAxis)}) ` +
    `antenna and of the interior doors ${inWords(meta.interiorDoors)}, and the deepest fade ` +
    `within the cell. No body loss here; the table below counts it. Walls cut away at ` +
    `${formatNumber(wallCutM, 1)} m.`
  );
}

/** The criterion as the coverage states it, with its comparison as a sign. */
export function criterionText(c: EcallCoverage): string {
  return c.criterion.replace(/\s*>=\s*/g, ' ≥ ');
}

/** The receivers' count, and whether each apartment has its own. */
export function receiversText(c: EcallCoverage): string {
  const apartments = new Set(c.receivers.map((r) => r.apartment));
  const own = apartments.size === c.receivers.length ? ', one per apartment' : '';
  return `${c.receivers.length}${own}`;
}

/** The solver's worst median convergence over the receivers. */
export function convergenceText(c: EcallCoverage): string {
  const worst = Math.max(...c.receivers.map((r) => r.convergenceMedianDb));
  return `within ${formatNumber(worst, 3)} dB (median)`;
}

/** The door states solved, and where closed doors give the lower path to the own receiver. */
export function doorsText(c: EcallCoverage, doors: readonly string[]): string {
  return `${inWords(doors)}; closed gives the lower path at ${formatPercent(c.closedDoorsLowerFraction, 1)} of the points scored (all heights)`;
}

/** The receiver's two polarisations, and where the cross-polar one gives the lower path. */
export function antennaText(c: EcallCoverage): string {
  return `vertical and cross-polar; cross-polar gives the lower path at ${formatPercent(c.crossPolarLowerFraction, 1)} of the points scored (all heights)`;
}

/** The table's caption: the case its rows are, and what "delivered" counts. */
export function deliveryCaption(
  c: EcallCoverage,
  table: { txDbm: number; bodyLossDb: number; rows: readonly DeliveryRow[] },
): string {
  const losses = [...new Set(c.scenarios.map((s) => s.bodyLossDb))].sort((a, b) => a - b);
  const years = c.frequency.years.map((y) => formatNumber(y, 0));
  return (
    `Simulated at ${formatSigned(table.txDbm, 0)} dBm with ${formatNumber(table.bodyLossDb, 0)} dB ` +
    `body loss, the largest of the ${inWords(losses.map((l) => formatNumber(l, 0)))} dB swept, ` +
    `sensitivity ${formatSigned(c.sensitivityDbm, 0)} dBm. Delivered: the share of the points ` +
    `where a press reaches the apartment's own receiver by the criterion above, over ` +
    `${c.frequency.pairs.toLocaleString('en-GB')} drawn pairs of pendant and receiver with each ` +
    `unit's carrier calibrated, the lower of years ${inWords(years)}. Worst 1%: the power the ` +
    `weakest 1% of the points receive at most.`
  );
}
