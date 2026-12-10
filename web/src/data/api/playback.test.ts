import { describe, expect, it } from 'vitest';
import type { AlarmView, EventView, TenantView, WingRecording } from '@/data/contract';
import { formatRecordingClock } from '@/lib/format';
import { jsonAsset } from '@/test/fixtures';
import wingNightUrl from '../../../public/recordings/wing_night.json.gz?inline';
import { clockAt } from './format';
import { alarmAt, alarmsAt, demoInstant, demoPlaybackT, isOpen, stateAt } from './playback';

/** The Demo snapshot as written by `vigil_cloud export` (web/public/tenants). */
const SNAPSHOT = import.meta.glob<unknown>('../../../public/tenants/**/*.json', {
  eager: true,
  import: 'default',
});
const ROOT = '../../../public/tenants/';
const read = <T>(rel: string): T => SNAPSHOT[`${ROOT}${rel}`] as T;
const manifest = read<{ nightStart: string; nightDurationS: number }>('manifest.json');
const demo = read<TenantView>('api/v1/t/demo.json');
const site = demo.sites[0]!;
const alarms = read<AlarmView[]>(`api/v1/t/demo/sites/${site.id}/alarms.json`);

describe('the Demo night clock', () => {
  it('puts playback time t at the instant the cloud replayed it, on the recording clock', async () => {
    // demo.rs night_start = the night's date + startClockS; web formatRecordingClock = startClockS + t.
    const wing = await jsonAsset<WingRecording>(wingNightUrl);
    for (const t of [0, 211.05, 600, manifest.nightDurationS - 1]) {
      const at = new Date(demoInstant(manifest.nightStart, t)).toISOString();
      expect(clockAt(at, site.timezone)).toBe(
        formatRecordingClock(wing.meta.startClockS, t, false),
      );
      expect(demoPlaybackT(manifest.nightStart, at)).toBeCloseTo(t, 3);
    }
  });
});

describe('alarms at an instant', () => {
  const end = demoInstant(manifest.nightStart, manifest.nightDurationS);

  it('end at the episode the cloud reports, and do not exist before they were raised', () => {
    expect(alarms.length).toBeGreaterThan(0);
    for (const a of alarms) {
      expect(alarmAt(a, end)).toEqual({
        at: a.changes.at(-1)!.at,
        stage: a.stage,
        severity: a.severity,
        headlineKind: a.headlineKind,
      });
      expect(alarmAt(a, Date.parse(a.raisedAt) - 1)).toBeNull();
      const times = a.changes.map((c) => Date.parse(c.at));
      expect(times).toEqual([...times].sort((x, y) => x - y));
    }
  });

  it("show Room 1's fall resolved only once the post-fall checks came: the room node refused the first try", () => {
    const apt1 = site.units.flatMap((u) => u.apartments).find((a) => a.siteModelId === 'apt-1')!;
    const fall = alarms.find((a) => a.apartmentId === apt1.id && a.headlineKind === 'Fall')!;
    const resolves = fall.commands.filter((c) => c.action === 'Resolve');
    expect(
      resolves.map((c) => (c.outcome === 'Applied' ? 'Applied' : Object.keys(c.outcome ?? {})[0])),
    ).toEqual(['Rejected', 'Applied']);
    expect(fall.refused.map((r) => r.action)).toEqual(['Resolve']);
    expect(fall.postFall).not.toBeNull();
    const before = alarmsAt(alarms, Date.parse(fall.refused[0]!.at)).find(
      (c) => c.alarm.id === fall.id,
    )!;
    expect(isOpen(before)).toBe(true);
    expect(alarmsAt(alarms, end).find((c) => c.alarm.id === fall.id)!.now.stage).toBe('Resolved');
  });
});

describe('room-node state at an instant', () => {
  const ev = (at: string, state: EventView['state']): EventView => ({
    id: at,
    siteId: 's',
    apartmentId: 'a',
    residentId: null,
    source: 'room-node',
    kind: 'StateChanged',
    severity: 'Info',
    message: '',
    state,
    deviceT: null,
    at,
  });

  it('is the last reported state at or before it', () => {
    const events = [
      ev('2026-11-12T02:00:00Z', 'LyingInBed'),
      ev('2026-11-12T02:01:00Z', null),
      ev('2026-11-12T02:02:00Z', 'SittingOnBedEdge'),
    ];
    expect(stateAt(events, Date.parse('2026-11-12T01:59:59Z'))).toBeNull();
    expect(stateAt(events, Date.parse('2026-11-12T02:01:30Z'))?.state).toBe('LyingInBed');
    expect(stateAt(events, Date.parse('2026-11-12T02:02:00Z'))?.state).toBe('SittingOnBedEdge');
  });
});
