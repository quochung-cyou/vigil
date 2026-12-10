// @vitest-environment jsdom
/**
 * The E-Call delivery table in a browser document, from the published coverage: one row per
 * pendant height with the share delivered, the worst 1% received and its margin, and facts and a
 * caption whose numbers are the file's. A file with other numbers shows other numbers, and the
 * files' note strings (bodyLossNote and the like) are never parsed into what the page shows.
 */
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import coverageText from '../../../../public/devices/ecall_coverage.json?raw';
import fieldText from '../../../../public/devices/ecall_field.json?raw';
import { deliveryTable, parseCoverage, parseFieldMeta } from '@/data/devices/devicesEvidence';
import { EcallDelivery } from './EcallDelivery';
import { legendTitle, reachCaption } from './ecallReachText';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);

afterEach(() => act(() => root.render(null)));

const doors = parseFieldMeta(JSON.parse(fieldText)).interiorDoors;

function show(raw: unknown) {
  const coverage = parseCoverage(raw);
  act(() => root.render(createElement(EcallDelivery, { coverage, doors })));
  return coverage;
}

/** Every string under a key ending in "note" (bodyLossNote, frequencyNote, …): the files' own. */
function notes(value: unknown): string[] {
  if (Array.isArray(value)) return value.flatMap(notes);
  if (value === null || typeof value !== 'object') return [];
  return Object.entries(value).flatMap(([k, v]) =>
    /note$/i.test(k) && typeof v === 'string' ? [v] : notes(v),
  );
}

/** Every string anywhere in a parsed object. */
function strings(value: unknown): string[] {
  if (typeof value === 'string') return [value];
  if (Array.isArray(value)) return value.flatMap(strings);
  if (value === null || typeof value !== 'object') return [];
  return Object.values(value).flatMap(strings);
}

const cells = (row: Element) => Array.from(row.querySelectorAll('td'), (td) => td.textContent);
const fact = (term: string) =>
  Array.from(container.querySelectorAll('dt')).find((dt) => dt.textContent === term)
    ?.nextElementSibling?.textContent;

describe('the E-Call delivery table in a document', () => {
  it('shows each pendant height of the published coverage, its numbers the file’s', () => {
    const c = show(JSON.parse(coverageText));
    const t = deliveryTable(c);
    const rows = Array.from(container.querySelectorAll('tbody tr'));
    expect(rows).toHaveLength(t.rows.length);
    expect(rows.length).toBe(new Set(c.scenarios.map((s) => s.heightM)).size);
    rows.forEach((row, i) => {
      const r = t.rows[i]!;
      const [height, delivered, p1, margin] = cells(row);
      expect(height).toBe(`${r.heightM.toFixed(2)} m`);
      expect(delivered).toBe(r.delivered === 1 ? '100%' : `${(100 * r.delivered).toFixed(2)}%`);
      expect(p1).toBe(
        `${r.ownRcuRxP1Dbm < 0 ? '−' : '+'}${Math.abs(r.ownRcuRxP1Dbm).toFixed(1)} dBm`,
      );
      expect(margin).toBe(`${r.marginDb.toFixed(0)} dB`);
    });
    expect(fact('Points scored')).toBe(
      `${c.scenarios[0]!.points.toLocaleString('en-GB')} per height, in every apartment room`,
    );
    expect(fact('Interior doors')).toContain('open and closed');
    expect(fact('Interior doors')).toContain(`${(100 * c.closedDoorsLowerFraction).toFixed(1)}%`);
    expect(fact('Receiver antenna')).toContain(`${(100 * c.crossPolarLowerFraction).toFixed(1)}%`);
    const caption = container.querySelector('p')?.textContent ?? '';
    expect(caption).toContain(`over ${c.frequency.pairs.toLocaleString('en-GB')} drawn pairs`);
    expect(container.textContent).not.toMatch(
      /not yet|pending|caveat|ledger|\bgaps?\b|\bN-\d{2}\b/i,
    );
  });

  it('a coverage with other numbers shows other numbers', () => {
    const raw = JSON.parse(coverageText) as {
      closedDoorsLowerFraction: number;
      scenarios: {
        deliveredOwnRcuWithFrequency: { calibratedYear10: number };
        ownRcuRxDbm: { p1: number };
      }[];
    };
    raw.closedDoorsLowerFraction = 0.125;
    for (const s of raw.scenarios) {
      s.deliveredOwnRcuWithFrequency.calibratedYear10 = 0.9876;
      s.ownRcuRxDbm.p1 = -71.25;
    }
    show(raw);
    const first = container.querySelector('tbody tr')!;
    const [, delivered, p1, margin] = cells(first);
    expect(delivered).toBe('98.76%');
    expect(p1).toBe('−71.3 dBm');
    expect(margin).toBe('47 dB');
    expect(fact('Interior doors')).toContain('12.5%');
  });

  it('a coverage without the door sets’ share, or with a scenario missing, is refused', () => {
    const raw = JSON.parse(coverageText) as Record<string, unknown> & { scenarios: unknown[] };
    const noDoors = { ...raw };
    delete noDoors.closedDoorsLowerFraction;
    expect(() => parseCoverage(noDoors)).toThrow(/closedDoorsLowerFraction/);
    expect(() => parseCoverage({ ...raw, scenarios: raw.scenarios.slice(1) })).toThrow(/scenarios/);
    expect(() => parseCoverage({ ...raw, closedDoorsLowerFraction: 1.5 })).toThrow(/share/);
  });

  it('the files’ notes stay in the files: the parsers keep none, the page shows none', () => {
    const rawCoverage: unknown = JSON.parse(coverageText);
    const rawField: unknown = JSON.parse(fieldText);
    const heads = [...notes(rawCoverage), ...notes(rawField)].map((n) => n.slice(0, 32));
    expect(heads.length).toBeGreaterThan(0);
    const field = parseFieldMeta(rawField);
    const kept = [...strings(parseCoverage(rawCoverage)), ...strings(field)];
    show(rawCoverage);
    const page = [container.textContent ?? '', reachCaption(field, 0.6), legendTitle(field)];
    for (const head of heads) {
      for (const s of kept) expect(s).not.toContain(head);
      for (const s of page) expect(s).not.toContain(head);
    }
  });
});
