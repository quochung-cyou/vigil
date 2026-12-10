/**
 * The E-Call reach on the System page: the devices panels place the reach map and its delivery
 * table, and every number their words state is the published files' (public/devices/), the
 * maps solved for the interior doors open and closed, each cell the worse of the two.
 */
import { describe, expect, it } from 'vitest';
import coverageText from '../../../../public/devices/ecall_coverage.json?raw';
import fieldText from '../../../../public/devices/ecall_field.json?raw';
import {
  deliveryTable,
  parseCoverage,
  parseFieldMeta,
  type EcallField,
} from '@/data/devices/devicesEvidence';
import {
  antennaText,
  convergenceText,
  criterionText,
  deliveryCaption,
  doorsText,
  heightLabel,
  inWords,
  legendTitle,
  reachCaption,
  receiverName,
  receiversText,
  weakestMargin,
} from './ecallReachText';

/** The panels' and views' own sources, as the perception tests read sources. */
const SOURCES = import.meta.glob<string>(
  ['./DevicesPanels.tsx', './EcallReachView.tsx', './EcallDelivery.tsx'],
  {
    query: '?raw',
    import: 'default',
    eager: true,
  },
);
const PANELS = SOURCES['./DevicesPanels.tsx'];

const coverage = () => parseCoverage(JSON.parse(coverageText));
const fieldJson = () => JSON.parse(fieldText) as Record<string, unknown>;
const meta = () => parseFieldMeta(fieldJson());

/** Words a customer-facing page does not carry (the site's rule for its texts). */
const NOT_ON_THE_SITE = /not yet|pending|caveat|ledger|\bgaps?\b|\bN-\d{2}\b|docs\/|until /i;

describe('the E-Call reach on the System page', () => {
  it('the devices panels place the reach map and the delivery table, before the bedroom audio', () => {
    expect(PANELS).toBeTruthy();
    const reach = PANELS!.indexOf('>E-Call pendant reach<');
    expect(reach).toBeGreaterThan(0);
    expect(PANELS!.indexOf('<EcallReachView />')).toBeGreaterThan(reach);
    expect(PANELS!.indexOf('<EcallDelivery ')).toBeGreaterThan(reach);
    expect(PANELS!.indexOf('Two-way audio, bedroom')).toBeGreaterThan(
      PANELS!.indexOf('<EcallDelivery '),
    );
  });

  it('the map caption is the field file: frequency, receivers, cell, polarisation and both door sets', () => {
    const m = meta();
    expect(m.interiorDoors).toEqual(['open', 'closed']);
    const caption = reachCaption(m, 0.6);
    expect(caption).toContain('869.225 MHz');
    expect(caption).toContain(`best of the ${m.receivers.length} receivers`);
    expect(caption).toContain('Each 10 cm cell');
    expect(caption).toContain('cross-polar (0.71, 0.71, 0)');
    expect(caption).toContain('interior doors open and closed');
    expect(caption).toContain('Walls cut away at 0.6 m.');
    expect(legendTitle(m)).toBe("dB above the receiver's sensitivity (+10 dBm pendant)");
    // Another file, other words: none of them is typed into the caption.
    const other = fieldJson();
    other.frequencyHz = 868.3e6;
    other.interiorDoors = { sets: ['open'], rule: 'one set' };
    (other.inputs as { doorSets: unknown[] }).doorSets.splice(1);
    const caption2 = reachCaption(parseFieldMeta(other), 0.6);
    expect(caption2).toContain('868.300 MHz');
    expect(caption2).toContain('interior doors open,');
    expect(caption2).not.toContain('closed');
  });

  it('the delivery words are the coverage file: points, criterion, door states, antenna, convergence', () => {
    const c = coverage();
    expect(receiversText(c)).toBe(`${c.receivers.length}, one per apartment`);
    expect(criterionText(c)).toBe('delivery probability within the first 6 attempts ≥ 0.999');
    expect(doorsText(c, ['open', 'closed'])).toBe(
      `open and closed; closed gives the lower path at ${(100 * c.closedDoorsLowerFraction).toFixed(1)}% of the points scored (all heights)`,
    );
    expect(antennaText(c)).toContain(`${(100 * c.crossPolarLowerFraction).toFixed(1)}%`);
    expect(convergenceText(c)).toMatch(/^within \d\.\d{3} dB \(median\)$/);
    const table = deliveryTable(c);
    const caption = deliveryCaption(c, table);
    expect(caption).toContain(
      `Simulated at +${table.txDbm} dBm with ${table.bodyLossDb} dB body loss`,
    );
    expect(caption).toContain('the largest of the 0, 5 and 10 dB swept');
    expect(caption).toContain('sensitivity −118 dBm');
    expect(caption).toContain(`over ${c.frequency.pairs.toLocaleString('en-GB')} drawn pairs`);
    expect(caption).toContain('the lower of years 1 and 10');
    // Another file, other words.
    const raw = JSON.parse(coverageText) as Record<string, unknown>;
    raw.closedDoorsLowerFraction = 0.25;
    expect(doorsText(parseCoverage(raw), ['open', 'closed'])).toContain('at 25.0% of the points');
  });

  it('the delivery table is each height at the lowest power swept with the largest body loss', () => {
    const c = coverage();
    const raw = JSON.parse(coverageText) as {
      scenarios: {
        heightM: number;
        txDbm: number;
        bodyLossDb: number;
        deliveredOwnRcuWithFrequency: { calibratedYear1: number; calibratedYear10: number };
        ownRcuRxDbm: { p1: number };
      }[];
    };
    const t = deliveryTable(c);
    expect(t.txDbm).toBe(Math.min(...raw.scenarios.map((s) => s.txDbm)));
    expect(t.bodyLossDb).toBe(Math.max(...raw.scenarios.map((s) => s.bodyLossDb)));
    const heights = [...new Set(raw.scenarios.map((s) => s.heightM))].sort((a, b) => a - b);
    expect(t.rows.map((r) => r.heightM)).toEqual(heights);
    expect(heights).toEqual(meta().heightsM);
    for (const r of t.rows) {
      const s = raw.scenarios.find(
        (x) => x.heightM === r.heightM && x.txDbm === t.txDbm && x.bodyLossDb === t.bodyLossDb,
      )!;
      const f = s.deliveredOwnRcuWithFrequency;
      expect(r.delivered).toBe(Math.min(f.calibratedYear1, f.calibratedYear10));
      expect(r.ownRcuRxP1Dbm).toBe(s.ownRcuRxDbm.p1);
      expect(r.marginDb).toBeCloseTo(s.ownRcuRxDbm.p1 - c.sensitivityDbm, 9);
    }
  });

  it('the readout names the weakest cell and a receiver by its apartment', () => {
    const marginDb = [new Float32Array([Number.NaN, 52, 41.5, 60])];
    const field = { meta: meta(), marginDb, serving: [new Uint8Array(4)] } as EcallField;
    expect(weakestMargin(field, 0)).toBe(41.5);
    expect(receiverName('apt-3')).toBe('apartment 3');
    expect(receiverName('rcu-x')).toBe('rcu-x');
    expect(heightLabel(0.15)).toBe('On the floor');
    expect(heightLabel(0.9)).toBe('0.90 m');
    expect(inWords(['a', 'b', 'c'])).toBe('a, b and c');
  });

  it('no word of the reach and delivery is a gap, a caveat or an internal reference', () => {
    const c = coverage();
    const m = meta();
    const words = [
      reachCaption(m, 0.6),
      legendTitle(m),
      deliveryCaption(c, deliveryTable(c)),
      doorsText(c, m.interiorDoors),
      antennaText(c),
      criterionText(c),
      convergenceText(c),
    ];
    for (const w of words) expect(w).not.toMatch(NOT_ON_THE_SITE);
    for (const [file, src] of Object.entries(SOURCES)) {
      // The JSX text of the views (between tags, not after an arrow's "=>"), not their comments.
      const code = src.replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, '');
      const jsxText = code.match(/(?<![=-])>[^<>{}]+</g) ?? [];
      expect(jsxText.length, file).toBeGreaterThan(0);
      for (const t of jsxText) expect(t, file).not.toMatch(NOT_ON_THE_SITE);
    }
  });
});
