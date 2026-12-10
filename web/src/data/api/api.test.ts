import { describe, expect, it } from 'vitest';
import type { AlarmView, ApartmentView, Layout, TenantView } from '@/data/contract';
import { homeModels, onboardingLight, windowState } from '@/scene/tenant/careHomes';
import { secondsSince, words } from './format';
import { ApiError, snapshotFile, snapshotSource } from './source';

/** The Demo snapshot as written by `vigil_cloud export` (web/public/tenants). */
const SNAPSHOT = import.meta.glob<unknown>('../../../public/tenants/**/*.json', {
  eager: true,
  import: 'default',
});

describe('snapshot source', () => {
  it('maps an API path to its export file', () => {
    expect(snapshotFile('/tenants', '/api/v1/t/demo')).toBe('/tenants/api/v1/t/demo.json');
    expect(snapshotFile('/tenants/', '/api/v1/t/demo/sites/x/alarms?after=3')).toBe(
      '/tenants/api/v1/t/demo/sites/x/alarms.json',
    );
  });

  it('is read-only', async () => {
    const s = snapshotSource('/tenants', () => Promise.reject(new Error('no network')));
    await expect(s.post('/api/v1/t/demo/alarms/x/ack')).rejects.toBeInstanceOf(ApiError);
    await expect(s.get('/api/v1/t/demo')).rejects.toMatchObject({ status: 0 });
  });
});

describe('the Demo snapshot', () => {
  const read = <T>(rel: string): T => {
    const v = SNAPSHOT[`../../../public/tenants/${rel}`];
    if (v === undefined) throw new Error(`the snapshot has no ${rel}`);
    return v as T;
  };
  const tenant = read<TenantView>('api/v1/t/demo.json');
  const site = tenant.sites[0];

  it('is the simulated care home, with its provenance', () => {
    const m = read<{ provenance: { command: string }; inputs: Record<string, string> }>(
      'manifest.json',
    );
    expect(tenant.demo).toBe(true);
    expect(m.provenance.command).toContain('vigil_cloud -- export');
    // vigil-cloud export.rs Manifest.inputs, a BTreeMap (so in key order): the wing night, the
    // layout record (demo::LAYOUT_RECORD) and the demo home's file (demo::HOME_RECORD).
    expect(Object.keys(m.inputs)).toEqual([
      'code/crates/vigil-world/demo_home.json',
      'fixtures/wing/layout.json',
      'web/public/recordings/wing_night.json.gz',
    ]);
  });

  it('has an alarm for every open call shown on the apartments', () => {
    expect(site).toBeDefined();
    if (!site) return;
    const alarms = read<AlarmView[]>(`api/v1/t/demo/sites/${site.id}/alarms.json`);
    const open = new Set(alarms.filter((a) => a.resolvedAt === null).map((a) => a.id));
    const shown = site.units
      .flatMap((u) => u.apartments)
      .flatMap((a) => (a.openAlarm ? [a.openAlarm.id] : []));
    expect(new Set(shown)).toEqual(open);
    expect(open.size).toBe(tenant.counts.openAlarms);
  });

  it("builds the home from each apartment's floor-plan document, windows lit by its state", () => {
    const apartments = tenant.sites.flatMap((s) => s.units.flatMap((u) => u.apartments));
    const docs = new Map(
      apartments.flatMap((a) =>
        a.map
          ? [[a.id, read<Layout>(`api/v1/t/demo/maps/${a.map.id}/document.json`)] as const]
          : [],
      ),
    );
    expect(docs.size).toBe(apartments.length);
    const [home] = homeModels(tenant.sites, docs);
    expect(home?.apartments.every((a) => a.mapped && a.walls.length > 0)).toBe(true);
    const windows = [...docs.values()]
      .flatMap((l) => l.openings)
      .filter((o) => o.kind === 'Window');
    expect(home?.apartments.flatMap((a) => a.windows)).toHaveLength(windows.length);
    // The documents share the home's frame, so apartments keep their places (no row fallback).
    const xs = home?.apartments.map((a) => a.centre[0]) ?? [];
    expect(new Set(xs.map((x) => Math.round(x))).size).toBeGreaterThan(1);
    // Each window is lit by its own apartment's state (the night decides whether an alarm is
    // still open when the snapshot is taken; the regenerated night resolves every one).
    const views = new Map(apartments.map((a) => [a.id, a]));
    for (const m of home?.apartments ?? []) {
      const v = views.get(m.apartmentId);
      expect(v, m.label).toBeDefined();
      if (v) expect(m.state, m.label).toBe(windowState(v));
    }
  });

  it('marks every door out of each apartment, whatever the order of its zones', () => {
    const apartments = tenant.sites.flatMap((s) => s.units.flatMap((u) => u.apartments));
    const docs = new Map(
      apartments.flatMap((a) =>
        a.map
          ? [[a.id, read<Layout>(`api/v1/t/demo/maps/${a.map.id}/document.json`)] as const]
          : [],
      ),
    );
    const exitsOf = (l: Layout) => l.zones.filter((z) => z.kind === 'ApartmentExit');
    const [home] = homeModels(tenant.sites, docs);
    for (const m of home?.apartments ?? []) {
      const doc = docs.get(m.apartmentId);
      expect(doc, m.label).toBeDefined();
      if (doc) expect(m.exits, m.label).toHaveLength(exitsOf(doc).length);
    }
    // A second door out (a patio door's zone), listed before the entry's: both are marked.
    const [id, doc] = [...docs.entries()][0] ?? [];
    expect(doc).toBeDefined();
    if (!id || !doc) return;
    const [entry] = exitsOf(doc);
    expect(entry).toBeDefined();
    const patio = {
      id: 'door-patio',
      kind: 'ApartmentExit' as const,
      polygon: [
        [0.0, 0.4],
        [0.5, 0.4],
        [0.5, 1.3],
        [0.0, 1.3],
      ] as [number, number][],
    };
    const two = new Map(docs).set(id, { ...doc, zones: [patio, ...doc.zones] });
    const before = homeModels(tenant.sites, docs)[0]?.apartments.find((m) => m.apartmentId === id);
    const after = homeModels(tenant.sites, two)[0]?.apartments.find((m) => m.apartmentId === id);
    expect(after?.exits).toHaveLength((before?.exits.length ?? 0) + 1);
    // The entry's mark stays where it was; the patio door's is its zone's middle, moved with the plan.
    expect(after?.exits.slice(1)).toEqual(before?.exits);
    const middle = (p: readonly [number, number][]) => {
      const xs = p.map((q) => q[0]);
      const ys = p.map((q) => q[1]);
      return [(Math.min(...xs) + Math.max(...xs)) / 2, (Math.min(...ys) + Math.max(...ys)) / 2];
    };
    const [patioMark, entryMark] = after?.exits ?? [];
    const [ex = NaN, ey = NaN] = entry ? middle(entry.polygon) : [];
    const [px = NaN, py = NaN] = middle(patio.polygon);
    expect((patioMark?.[0] ?? NaN) - (entryMark?.[0] ?? NaN)).toBeCloseTo(px - ex, 6);
    expect((patioMark?.[1] ?? NaN) - (entryMark?.[1] ?? NaN)).toBeCloseTo(py - ey, 6);
  });

  it("lights an apartment's windows as an alarm while it has an open alarm", () => {
    // The regenerated night resolves every alarm by the snapshot's end, so open one on a copy.
    const open = { severity: 'Alarm' } as AlarmView;
    const sites = tenant.sites.map((s, i) =>
      i > 0
        ? s
        : {
            ...s,
            units: s.units.map((u, j) =>
              j > 0
                ? u
                : {
                    ...u,
                    apartments: u.apartments.map((a, k) => (k > 0 ? a : { ...a, openAlarm: open })),
                  },
            ),
          },
    );
    const target = sites[0]?.units[0]?.apartments[0];
    expect(target).toBeDefined();
    const [home] = homeModels(sites, new Map());
    expect(home?.apartments.find((m) => m.apartmentId === target?.id)?.state).toBe('alarm');
    expect(home?.apartments.filter((m) => m.state === 'alarm')).toHaveLength(1);
  });

  it('lays apartments without a map out as plots, marked unmapped', () => {
    const [home] = homeModels(tenant.sites, new Map());
    expect(home?.apartments.every((a) => !a.mapped && a.floors.length === 1)).toBe(true);
  });
});

describe('window light', () => {
  const base = {
    resident: { id: 'r' },
    openAlarm: null,
    lastState: null,
  } as unknown as ApartmentView;
  it('follows the resident, the open call and the last state', () => {
    expect(windowState({ ...base, resident: null })).toBe('dark');
    expect(windowState(base)).toBe('occupied');
    expect(
      windowState({ ...base, lastState: { state: 'SittingOnBedEdge', deviceT: 0, at: '' } }),
    ).toBe('attention');
    expect(windowState({ ...base, openAlarm: { severity: 'Alarm' } as AlarmView })).toBe('alarm');
  });

  it("onboarding draws an apartment being set up as a visible block, never the night's dark", () => {
    const at = (status: ApartmentView['status']) => onboardingLight({ ...base, status });
    expect(['Setup', 'Mapping'].map((s) => at(s as ApartmentView['status']))).toEqual([
      'pending',
      'pending',
    ]);
    expect([at('Review'), at('Commissioning'), at('Live')]).toEqual([
      'attention',
      'attention',
      'occupied',
    ]);
    const all: ApartmentView['status'][] = ['Setup', 'Mapping', 'Review', 'Commissioning', 'Live'];
    expect(all.map(at)).not.toContain('dark');
  });
});

describe('words', () => {
  it('reads seconds between instants and variant names', () => {
    expect(secondsSince('2026-11-12T02:00:00Z', Date.parse('2026-11-12T02:43:00Z'))).toBe(43 * 60);
    expect(words('SittingOnBedEdge')).toBe('Sitting on bed edge');
  });
});
