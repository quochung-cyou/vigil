import { describe, expect, it } from 'vitest';
import { designHardware as hw } from '@/scene/robot/designFixture';
import { estimateWidth } from '@/ui/hooks/useTextWidth';
import { bomRows, bomStatus, keyFact } from './bom';
import { robotReadout } from './robotReadout';
import { danglingLinks, linksOf } from './wiring';
import { LABEL_FONT, MAX_WIDTH, layoutWiring } from './wiringLayout';

describe('bill of materials (shipped export)', () => {
  it('lists every vigil-hw BOM line with its datasheets', () => {
    const rows = bomRows(hw);
    expect(rows).toHaveLength(hw.bom.length);
    for (const r of rows) {
      if (r.status === 'verified') expect(r.sources.length).toBeGreaterThan(0);
      expect(r.sources).toHaveLength(r.line.datasheets.length);
    }
  });

  it('keeps what cannot be verified in one open list, each with its reason', () => {
    expect(hw.open.length).toBeGreaterThan(0);
    for (const o of hw.open) expect(o.reason.length).toBeGreaterThan(10);
    // Verified, or partly verified: the inputs that have no datasheet marked [M], or the parts
    // not chosen yet named by an open item (the BOM header's definition, vigil-hw docs.rs).
    for (const b of hw.bom) {
      expect(['verified', 'partial']).toContain(bomStatus(b));
      if (bomStatus(b) === 'partial') {
        const named = hw.open.some((o) => o.item.startsWith(b.subsystem));
        expect(b.status.includes('[M]') || (b.status.includes('not chosen') && named), b.status).toBe(
          true,
        );
      }
    }
  });

  it('shows one fact per row, not a status pill', () => {
    const rows = bomRows(hw);
    for (const r of rows) {
      const fact = keyFact(r.line);
      expect(fact.length).toBeGreaterThan(3);
      expect(r.line.keySpec.startsWith(fact)).toBe(true);
    }
  });

  it('has no part that is not used, and the safety controller is verified', () => {
    // Parts out of the design (the Hailo-8, audit E-10) leave the BOM instead of staying as "not used".
    expect(hw.bom.filter((b) => bomStatus(b) === 'unused')).toEqual([]);
    expect(bomStatus(hw.bom.find((b) => b.subsystem === 'Safety controller')!)).toBe('verified');
  });
});

describe('robotReadout', () => {
  it('takes the design target, height range and computed checks from the export', () => {
    const r = robotReadout(hw);
    expect(r.massTargetKg).toBe(22);
    expect(r.ballastShare).toBeGreaterThan(0);
    expect(r.heightRangeM[0]).toBeCloseTo(0.52, 6);
    expect(r.heightRangeM[1]).toBeCloseTo(1.22, 6);
    expect(r.rimTipLoadN).toBeGreaterThan(200);
    expect(r.clutchNm).toBeLessThanOrEqual(25);
  });
});

describe('wiring (shipped export)', () => {
  it('joins only known parts, and the safety controller drives the motors', () => {
    expect(danglingLinks(hw.wiring)).toEqual([]);
    const drivers = linksOf(hw.wiring, 'drivers').map((l) => l.from);
    expect(drivers).toContain('safety');
    expect(drivers).not.toContain('main');
  });

  // The widest layout, and a phone's panel at 390 and 360 px (#264: the diagram takes its panel's
  // width there).
  const widths = [MAX_WIDTH, 316, 288];

  it('names every part in full, its lines the label in order', () => {
    for (const width of widths) {
      const { nodes } = layoutWiring(hw.wiring, width, estimateWidth(LABEL_FONT));
      for (const n of nodes) expect(n.lines.join(' ')).toBe(n.label.split(/\s+/).join(' '));
    }
  });

  it('lays every part out inside the width without overlap', () => {
    for (const width of widths) {
      const { nodes } = layoutWiring(hw.wiring, width, estimateWidth(LABEL_FONT));
      expect(nodes).toHaveLength(hw.wiring.nodes.length);
      for (const a of nodes) {
        expect(a.x).toBeGreaterThanOrEqual(-1e-6);
        expect(a.x + a.w).toBeLessThanOrEqual(width + 1e-6);
        for (const b of nodes) {
          if (a === b || a.y !== b.y) continue;
          expect(a.x + a.w <= b.x + 1e-6 || b.x + b.w <= a.x + 1e-6).toBe(true);
        }
      }
    }
  });
});

describe('safety scenarios and checks (shipped export)', () => {
  it('every rule passes', () => {
    for (const s of hw.safety.scenarios)
      for (const r of s.rules) expect(r.pass, `${s.name}: ${r.rule}`).toBe(true);
    for (const c of hw.checks) expect(c.pass, c.name).toBe(true);
    for (const r of hw.mujoco.rules) expect(r.pass, r.rule).toBe(true);
  });
});
