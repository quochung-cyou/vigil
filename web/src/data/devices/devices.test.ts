import { describe, expect, it, vi } from 'vitest';
import coverageText from '../../../public/devices/ecall_coverage.json?raw';
import acousticsText from '../../../public/devices/bedroom_acoustics.json?raw';
import supervisorText from '../../../public/devices/supervisor_rcu.json?raw';
import fieldText from '../../../public/devices/ecall_field.json?raw';
import { rayOpacity, resolveCssColor } from '@/scene/devices/rays';
import {
  luminance,
  MARGIN_RAMP,
  marginColor,
  marginDomain,
  marginTicks,
} from '@/scene/devices/marginRamp';
import {
  axisText,
  decodeField,
  hardestCoverage,
  parseAcoustics,
  parseCoverage,
  parseFieldMeta,
  parseSupervisorPlan,
  withoutAuditIds,
} from './devicesEvidence';
import { loadField } from './devicesStore';

// A synthetic field in the published encoding: 1 height, 3 x 2 cells; the last cell has no data.
// (The published ecall_field.bin is checked by tools/radio/export_field.py --check, by
// tools/devices/sync_web.py --check and, in the browser, against its sha256 by loadField.)
const PUBLISHED = parseFieldMeta(JSON.parse(fieldText));
const fieldBytes = new Uint8Array([200, 0, 210, 1, 220, 2, 230, 0, 240, 1, 255, 0]);
async function sha256Hex(b: Uint8Array<ArrayBuffer>): Promise<string> {
  const d = await crypto.subtle.digest('SHA-256', b);
  return Array.from(new Uint8Array(d), (x) => x.toString(16).padStart(2, '0')).join('');
}
async function syntheticMetaText(): Promise<string> {
  const meta = JSON.parse(fieldText) as Record<string, unknown>;
  meta.heightsM = [0.15];
  meta.grid = { nx: 3, ny: 2, dxM: 0.1, originM: [0, 0] };
  meta.binSha256 = await sha256Hex(fieldBytes);
  return JSON.stringify(meta);
}

describe('published device results', () => {
  it('parse, and the E-Call headline is the floor case at the compliant power with the largest body loss', () => {
    const c = parseCoverage(JSON.parse(coverageText));
    expect(c.receivers.length).toBeGreaterThan(0);
    const h = hardestCoverage(c);
    expect(h).not.toBeNull();
    expect(h!.heightM).toBe(Math.min(...c.scenarios.map((s) => s.heightM)));
    expect(h!.bodyLossDb).toBe(Math.max(...c.scenarios.map((s) => s.bodyLossDb)));
    for (const s of c.scenarios) {
      expect(s.deliveredOwnRcu).toBeGreaterThanOrEqual(0);
      expect(s.deliveredSiteNetwork).toBeGreaterThanOrEqual(s.deliveredOwnRcu - 1e-12);
      // With the carriers' offsets counted, a point is delivered at most where power alone does.
      for (const f of [s.deliveredOwnRcuCalibrated.year1, s.deliveredOwnRcuCalibrated.year10])
        expect(f).toBeLessThanOrEqual(s.deliveredOwnRcu + 1e-12);
    }
    expect(c.frequency.years).toEqual([1, 10]);
    expect(c.frequency.pairs).toBeGreaterThan(0);
  });

  it('the coverage is the worse of both door sets and both polarisations, and says where each is lower', () => {
    const c = parseCoverage(JSON.parse(coverageText));
    for (const f of [c.closedDoorsLowerFraction, c.crossPolarLowerFraction]) {
      expect(f).toBeGreaterThan(0);
      expect(f).toBeLessThan(1);
    }
    const raw = JSON.parse(coverageText) as Record<string, unknown>;
    delete raw.closedDoorsLowerFraction;
    expect(() => parseCoverage(raw)).toThrow(/closedDoorsLowerFraction/);
  });

  it('the map and the table are of the same runs: door sets, manifests, heights and receivers', () => {
    const cov = JSON.parse(coverageText) as {
      inputs: { fullSet: { runs: { interiorDoors: string; sha256: string }[] } };
      receivers: { apartment: string; positionM: number[] }[];
    };
    const fld = JSON.parse(fieldText) as {
      inputs: {
        doorSets: { interiorDoors: string; channelManifest: string; crossPolarManifest: string }[];
      };
    };
    const runs = cov.inputs.fullSet.runs;
    expect(PUBLISHED.interiorDoors).toEqual(['open', 'closed']);
    expect([...new Set(runs.map((r) => r.interiorDoors))]).toEqual(PUBLISHED.interiorDoors);
    // Each door set's two polarisations are two of the coverage's four runs, for that door state.
    const named = fld.inputs.doorSets.flatMap((d) =>
      [d.channelManifest, d.crossPolarManifest].map((sha) => `${d.interiorDoors} ${sha}`),
    );
    expect(named.sort()).toEqual(runs.map((r) => `${r.interiorDoors} ${r.sha256}`).sort());
    const heights = [...new Set(parseCoverage(cov).scenarios.map((s) => s.heightM))].sort(
      (a, b) => a - b,
    );
    expect(PUBLISHED.heightsM).toEqual(heights);
    expect(PUBLISHED.receivers.map((r) => [r.apartment, ...r.positionM])).toEqual(
      cov.receivers.map((r) => [r.apartment, ...r.positionM]),
    );
  });

  it('a field whose door sets are not the runs it names is refused', () => {
    const one = JSON.parse(fieldText) as Record<string, unknown>;
    (one.inputs as { doorSets: unknown[] }).doorSets.splice(1);
    expect(() => parseFieldMeta(one)).toThrow(/names the runs of open/);
    const none = JSON.parse(fieldText) as Record<string, unknown>;
    delete none.interiorDoors;
    expect(() => parseFieldMeta(none)).toThrow(/interiorDoors/);
  });

  it('acoustics have one reverberation time per band, STI in [0, 1] and six reflections per path', () => {
    const a = parseAcoustics(JSON.parse(acousticsText));
    expect(a.t30.length).toBe(a.bandsHz.length);
    for (const p of a.paths) {
      expect(p.stiWideband).toBeGreaterThanOrEqual(0);
      expect(p.stiWideband).toBeLessThanOrEqual(1);
      expect(p.stiG711).toBeLessThanOrEqual(p.stiWideband);
      expect(p.firstOrder).toHaveLength(6);
      // Every reflection point lies on the room's boundary and arrives after the direct sound.
      for (const r of p.firstOrder) {
        expect(r.delayMs).toBeGreaterThanOrEqual(0);
        const onFace = r.point.some(
          (v, i) => Math.abs(v) < 1e-6 || Math.abs(v - a.sizeM[i]!) < 1e-6,
        );
        expect(onFace).toBe(true);
      }
    }
  });

  it('the supervisor plan keeps the alarm path above perception', () => {
    const plan = parseSupervisorPlan(JSON.parse(supervisorText));
    const prio = (n: string) => plan.find((p) => p.name === n)!.priority;
    expect(prio('care-node')).toBeGreaterThan(prio('ceiling-node'));
  });

  it("the plan's words carry no internal audit reference", () => {
    const plan = parseSupervisorPlan(JSON.parse(supervisorText));
    for (const p of plan) expect(p.rationale, p.name).not.toMatch(/docs\/audit|\b[A-Z]-\d{2}\b/);
    expect(withoutAuditIds('(227 ms max measured on the host, docs/audit E-09) many times')).toBe(
      '(227 ms max measured on the host) many times',
    );
  });

  it('the published field metadata parses: grid, receivers and walls', () => {
    expect(PUBLISHED.nx * PUBLISHED.ny).toBeGreaterThan(0);
    expect(PUBLISHED.receivers.length).toBeGreaterThan(0);
    expect(PUBLISHED.walls.length).toBeGreaterThan(0);
    expect(PUBLISHED.binSha256).toMatch(/^[0-9a-f]{64}$/);
  });

  it('the published field is the worse of two receiver polarisations, and says which', () => {
    // A horizontal unit axis: the receiver's cross-polar part (the vertical is the other).
    const [x, y, z] = PUBLISHED.crossPolarAxis;
    expect(Math.hypot(x, y, z)).toBeCloseTo(1, 6);
    expect(z).toBeCloseTo(0, 9);
    expect(axisText([Math.SQRT1_2, Math.SQRT1_2, 0])).toBe('0.71, 0.71, 0');
    const meta = JSON.parse(fieldText) as Record<string, unknown>;
    delete meta.polarisation;
    expect(() => parseFieldMeta(meta)).toThrow(/polarisation/);
  });

  it('the field decodes codes into margins above sensitivity, and no-data cells into NaN', async () => {
    const meta = parseFieldMeta(JSON.parse(await syntheticMetaText()));
    const f = decodeField(meta, fieldBytes);
    const m = Array.from(f.marginDb[0] ?? []);
    // margin = tx + code * 0.5 - 140 - sensitivity, at +10 dBm and -118 dBm.
    expect(m[0]).toBeCloseTo(10 + 200 * 0.5 - 140 + 118);
    expect(Number.isNaN(m[5])).toBe(true);
    expect(Array.from(f.serving[0] ?? [])).toEqual([0, 1, 2, 0, 1, 0]);
    expect(() => decodeField(meta, fieldBytes.subarray(1))).toThrow();
  });

  it('the field loader checks the binary against its sha256', async () => {
    const files: Record<string, BodyInit> = {
      'ecall_field.json': await syntheticMetaText(),
      'ecall_field.bin': fieldBytes,
    };
    const fetchOk = (u: string) => Promise.resolve(new Response(files[u]));
    await expect(loadField((n) => n, fetchOk)).resolves.toBeTruthy();
    const tampered = new Uint8Array(fieldBytes);
    tampered[0] = 201;
    const fetchBad = (u: string) =>
      Promise.resolve(new Response(u.endsWith('.bin') ? tampered : files[u]));
    await expect(loadField((n) => n, fetchBad)).rejects.toThrow(/sha256/);
  });

  it('a malformed file is an error, never a default', () => {
    expect(() => parseCoverage({ scenarios: [] })).toThrow();
    expect(() => parseSupervisorPlan({ processes: [{ name: 'x' }] })).toThrow();
  });
});

describe('device visual encodings', () => {
  it('the margin ramp is one hue getting strictly lighter, and clamps outside its domain', () => {
    for (let i = 1; i < MARGIN_RAMP.length; i++)
      expect(luminance(MARGIN_RAMP[i]!)).toBeGreaterThan(luminance(MARGIN_RAMP[i - 1]!));
    const domain = [40, 100] as const;
    const lo = [0, 0, 0];
    const below = [0, 0, 0];
    marginColor(domain[0], domain, lo);
    marginColor(domain[0] - 30, domain, below);
    expect(below).toEqual(lo);
  });

  it("the map's scale holds every cell of every height, its ends and ticks on whole 10 dB", () => {
    const d = marginDomain([new Float32Array([Number.NaN, 35.5, 70]), new Float32Array([92.5])]);
    expect(d).toEqual([30, 100]);
    expect(marginTicks(d)).toEqual([30, 40, 50, 60, 70, 80, 90, 100]);
    expect(marginDomain([new Float32Array([Number.NaN])])).toEqual([0, 10]);
    expect(marginDomain([new Float32Array([50])])).toEqual([50, 60]);
  });

  it('ray opacity follows the level and stays visible', () => {
    expect(rayOpacity(0)).toBeCloseTo(0.9);
    expect(rayOpacity(-40)).toBeCloseTo(0.15);
    expect(rayOpacity(-6)).toBeGreaterThan(rayOpacity(-12));
  });

  it('three.js colours resolve from the CSS tokens; a missing token is an error', () => {
    const root = {} as Element;
    vi.stubGlobal('getComputedStyle', () => ({
      getPropertyValue: (n: string) => (n === '--viz-series-1' ? ' #3987e5 ' : ''),
    }));
    try {
      expect(resolveCssColor('var(--viz-series-1)', root)).toBe('#3987e5');
      expect(() => resolveCssColor('var(--viz-series-9)', root)).toThrow(/not defined/);
      expect(resolveCssColor('#6b6a65', root)).toBe('#6b6a65');
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
