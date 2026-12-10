/**
 * The simulated carers' response times on the site (audit C-09). Their
 * timings are design values [D], far faster than measured care-home practice,
 * so every place that shows one carries the timing note, and the times stay
 * labelled until a model fitted to measured alarm responses replaces them.
 */
import { readdir, readFile } from 'node:fs/promises';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import {
  STAFF_TIMING_NOTE,
  type AlarmView,
  type DayRecording,
  type ResidentDay,
  type TenantView,
  type WingRecording,
} from '@/data/contract';
import { alarmsAt } from '@/data/api/playback';
import { DaySummaryPanel } from '@/dashboard/day/DaySummaryPanel';
import { medianArrivalS } from '@/dashboard/day/daySummary';
import { FamilyNightPanel } from '@/dashboard/family/FamilyNightPanel';
import { familyNight } from '@/dashboard/family/familyNight';
import type { FamilySummary } from '@/dashboard/family/familySummary';
import { StaffCalls } from '@/pages/tenants/site/SiteNow';
import { raise, recordedEpisode } from '@/test/episodes';
import { publicJson, publicJsonOrGz } from './publicData';

const SRC = fileURLToPath(new URL('../src/', import.meta.url));

/** Where a staff response time comes from in the site's data. */
const STAFF_TIME = /\b(staffArrivedAt|staffResponseS|fallHelpS|medianArrivalS)\b/;
/** What a file that shows one renders (or, for a tile builder, sets). */
const NOTE = /\b(StaffTimingNote|staffTiming)\b/;
/** Files that read a staff response time without showing it as a duration. */
const SHOWS_NO_DURATION: Record<string, string> = {
  'dashboard/day/daySummary.ts': 'computes the median arrival for the Day tile',
  'dashboard/family/familyNight.ts': 'builds the family summary for the tiles',
  'dashboard/family/familySummary.ts': 'builds the family summary for the tiles',
  'data/home/episodes.ts': "computes a fall's time to help for the tiles",
  'pages/tenants/StaffAppPage.tsx': 'shows the clock time staff arrived, not a duration',
};

async function sourceFiles(dir: string): Promise<string[]> {
  const out: string[] = [];
  for (const e of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, e.name);
    if (e.isDirectory()) {
      if (e.name !== 'generated') out.push(...(await sourceFiles(path)));
    } else if (/\.tsx?$/.test(e.name) && !/\.test\.tsx?$/.test(e.name)) {
      out.push(path);
    }
  }
  return out;
}

/** The note as rendered: the short form, the full note on hover. */
const titled = `title="${STAFF_TIMING_NOTE.full.replaceAll('&', '&amp;')}">${STAFF_TIMING_NOTE.short}<`;
const notes = (html: string) => html.split(titled).length - 1;

describe("The simulated carers' response times (audit C-09)", () => {
  it('[C-09] every file that reads a staff response time shows the timing note with it', async () => {
    const missing: string[] = [];
    for (const path of await sourceFiles(SRC)) {
      const text = await readFile(path, 'utf8');
      const rel = relative(SRC, path);
      if (STAFF_TIME.test(text) && !NOTE.test(text) && !(rel in SHOWS_NO_DURATION)) {
        missing.push(rel);
      }
    }
    expect(missing).toEqual([]);
  });

  it("[C-09] the Demo's staff calls carry the note under each response time", async () => {
    const tenant = await publicJson<TenantView>('tenants/api/v1/t/demo.json');
    expect(tenant.demo).toBe(true);
    for (const site of tenant.sites) {
      const alarms = await publicJson<AlarmView[]>(
        `tenants/api/v1/t/demo/sites/${site.id}/alarms.json`,
      );
      const end = Math.max(...alarms.flatMap((a) => [a.raisedAt, a.staffArrivedAt ?? a.raisedAt]).map(Date.parse));
      const calls = alarmsAt(alarms, end);
      const answered = calls.filter((c) => c.alarm.staffArrivedAt !== null).length;
      expect(answered).toBeGreaterThan(0);
      const render = (simulatedCarers: boolean) =>
        renderToStaticMarkup(
          createElement(StaffCalls, { calls, labels: new Map(), at: end, timeZone: 'UTC', simulatedCarers }),
        );
      expect(notes(render(true))).toBe(answered);
      // A real home's staff app times are its own: no note there.
      expect(notes(render(false))).toBe(0);
    }
  });

  it('[C-09] the Day and Family tiles carry the note under the carer times', async () => {
    const day = await publicJson<DayRecording>('recordings/day.json');
    const dayNotes = (resident: ResidentDay) =>
      notes(renderToStaticMarkup(createElement(DaySummaryPanel, { day, resident })));
    const familyNotes = (resident: ResidentDay, summary: FamilySummary) =>
      notes(renderToStaticMarkup(createElement(FamilyNightPanel, { day, resident, summary })));
    for (const resident of day.residents) {
      const id = resident.info.id;
      // As shipped: the note wherever a carer's time shows, and nowhere else.
      const summary = familyNight(day, resident);
      expect(dayNotes(resident), id).toBe(medianArrivalS(resident) ? 1 : 0);
      expect(familyNotes(resident, summary), id).toBe(summary.falls > 0 && summary.fallHelpS !== null ? 1 : 0);
      // With a carer arriving 50 s after a fall (the shipped day may hold none).
      const answered = recordedEpisode([raise(3600, 'Fall')], { residentId: id, arrivedT: 3650 });
      expect(dayNotes({ ...resident, episodes: [answered] }), id).toBe(1);
      expect(familyNotes(resident, { ...summary, falls: 1, fallHelpS: 50 }), id).toBe(1);
    }
  });

  it('[C-09] staff response times come from a model fitted to measured alarm responses', async () => {
    // Open by design: the night's staffing and response timings are [D]
    // (vigil_world::staff). This passes once they are fitted to measured
    // bed-exit or fall alarm responses; then the note goes too.
    const wing = await publicJsonOrGz<WingRecording>('recordings/wing_night.json');
    const designed = wing.meta.sources.filter((s) => /response timings/i.test(s) && s.includes('[D]'));
    expect(designed).toEqual([]);
  });
});
