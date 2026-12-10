/**
 * The night's false alerts, marked on the alert itself (the simulation lens).
 * The Ward counts them (`ApartmentSummary.falseAlerts`); over the shipped
 * night, every room-node alert the scoring found false carries the mark in
 * every view that lists alerts, no true alert carries it, and the product's
 * views (the cloud's) never read the simulation's check.
 */
import { readdir, readFile } from 'node:fs/promises';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import type { CareEvent, Recording, WingApartment } from '@/data/contract';
import { feedEvents } from '@/dashboard/alarms/alarmFilters';
import { AlarmItem } from '@/dashboard/alarms/AlarmItem';
import { loadedFalseAlertOf, type FalseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { ScrubberTick } from '@/dashboard/playback/Scrubber';
import { buildTicks, type Tick } from '@/dashboard/playback/scrubberTicks';
import { eventMarkerHover } from '@/dashboard/timeline/hoverInfo';
import { markerEvents } from '@/dashboard/timeline/ribbon';
import { DEFAULT_RECORDING } from '@/data/config';
import { parseRecording } from '@/data/feeds/loadRecording';
import { apartmentRecordingId } from '@/data/home/apartments';
import { homeEpisodes } from '@/data/home/episodes';
import { falseAlerts, isRoomNodeAlert } from '@/data/home/falseAlerts';
import { parseNightLog, useNightLogStore } from '@/data/home/nightLog';
import { parseWing } from '@/data/home/parseWing';
import { wingTimeline } from '@/data/home/wingDerive';
import { useWingStore } from '@/data/home/wingStore';
import { publicJsonOrGz } from './publicData';

const SRC = fileURLToPath(new URL('../src/', import.meta.url));

const wing = parseWing(await publicJsonOrGz('recordings/wing_night.json'));
const log = parseNightLog(await publicJsonOrGz('recordings/wing_night_log.json'));
const verdicts = falseAlerts(wing, log);
const recordings: { apartment: WingApartment; recording: Recording }[] = await Promise.all(
  wing.apartments.map(async (apartment) => ({
    apartment,
    recording: parseRecording(
      await publicJsonOrGz(`recordings/${apartmentRecordingId(apartment.id, wing.meta.id)}.json`),
    ),
  })),
);

/**
 * False by the published scoring, stated on its own: a room-node alert that
 * no detected true event of its apartment names (same kind, same tick to
 * the millisecond). The views' marks must agree with it alert by alert.
 */
function scoredFalse(event: CareEvent): boolean {
  const apartment = wing.apartments.find((a) => a.ceilingNodeId === event.source);
  if (!apartment || !isRoomNodeAlert(event, apartment)) return false;
  const summary = wing.summaries.find((s) => s.apartmentId === apartment.id);
  return !summary?.detection.some(
    (d) => d.kind === event.kind && d.detectedT !== null && Math.abs(d.detectedT - event.t) < 1e-3,
  );
}

/** How React writes text into markup. */
const escaped = (s: string) =>
  s
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#x27;');
/** A string as a regular expression that matches it literally. */
const literal = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/**
 * A playback-bar tick as the bar renders it: true when it carries its text
 * in a role=tooltip bubble and no native title (a false alert's tick; the
 * range input over the track would hide a title), false when it keeps the
 * title and has no bubble (every other tick). Anything else fails here.
 */
function tickBubble(tick: Tick): boolean {
  const html = renderToStaticMarkup(
    createElement(ScrubberTick, { tick, open: false, bubbleId: 'b' }),
  );
  const bubble = new RegExp(`role="tooltip"[^>]*>${literal(escaped(tick.title))}</span>`).test(
    html,
  );
  const titled = html.includes(`title="${escaped(tick.title)}"`);
  expect(bubble !== titled, `${tick.key}: a bubble or a title, never both or neither`).toBe(true);
  return bubble;
}

interface Listed {
  event: CareEvent;
  /** The view shows the mark on this alert. */
  marked: boolean;
}

/** Every view that lists the alerts of one recording, as it shows them. */
function views(
  events: readonly CareEvent[],
  residentId: string,
  startClockS: number,
  of: FalseAlertOf,
) {
  const end = events.length ? (events[events.length - 1]?.t ?? 0) : 0;
  const alarmFeed = (compact: boolean): Listed[] =>
    feedEvents(events, { t: end, filter: 'all', residentId }).map((event) => {
      const f = of(event);
      const html = renderToStaticMarkup(
        createElement(AlarmItem, { event, startClockS, now: end, compact, falseAlert: f }),
      );
      // The mark, and its reason in the in-page bubble (ui/TipBubble: hover and the row's focus).
      const marked =
        f !== null &&
        html.includes(`${escaped(f.mark)}<span id=`) &&
        new RegExp(`role="tooltip"[^>]*>${literal(escaped(f.reason))}</span>`).test(html) &&
        !html.includes(`title="${escaped(f.reason)}"`);
      expect(html.includes('False alert'), `${event.kind} at ${event.t} s`).toBe(f !== null);
      return { event, marked };
    });
  const timeline: Listed[] = markerEvents(events, residentId).map((event) => {
    const f = of(event);
    const hover = eventMarkerHover(
      { t: event.t, x: 0, tone: 'neutral', events: [event] },
      0,
      startClockS,
      of,
    );
    const row = hover.rows[0]?.value ?? '';
    const marked = f !== null && row.includes(f.mark) && (hover.footer ?? '').includes(f.reason);
    expect(row.includes('False alert'), `${event.kind} at ${event.t} s`).toBe(f !== null);
    return { event, marked };
  });
  const ticks = buildTicks(events, 0, end + 1, startClockS, of);
  const scrubber: Listed[] = events
    .filter((e) => e.kind !== 'StateChanged')
    .map((event, i) => {
      const tick = ticks[i];
      const f = of(event);
      const marked =
        f !== null &&
        tick?.falseAlert === true &&
        tick.title.includes(`${f.mark}. ${f.reason}`) &&
        tickBubble(tick);
      expect(tick?.title.includes('False alert'), `${event.kind} at ${event.t} s`).toBe(f !== null);
      if (tick && f === null) expect(tickBubble(tick), `${event.kind} at ${event.t} s`).toBe(false);
      return { event, marked };
    });
  return {
    'events list': alarmFeed(true),
    'events list (full)': alarmFeed(false),
    'state timeline': timeline,
    // The feed's timeline: the Physics page's bar, with the wing and its log loaded.
    'playback bar on the feed': scrubber,
  };
}

describe("The night's false alerts, marked on the alert (simulation lens)", () => {
  it("reads back each apartment's false alerts from the scoring, as many as it counts", () => {
    expect(verdicts.problems).toEqual([]);
    for (const s of wing.summaries) {
      expect(
        verdicts.alerts.filter((a) => a.apartmentId === s.apartmentId).length,
        s.apartmentId,
      ).toBe(s.falseAlerts);
    }
    expect(verdicts.alerts.length).toBe(wing.meta.acceptance?.falseAlerts);
    for (const a of verdicts.alerts)
      expect(scoredFalse(a.event), `${a.apartmentId} ${a.event.t}`).toBe(true);
  });

  it('every false alert carries the mark in each apartment view that lists alerts, and no true alert does', () => {
    for (const { apartment, recording } of recordings) {
      const summary = wing.summaries.find((s) => s.apartmentId === apartment.id);
      // As the views read it (useFalseAlertOf): the wing and its night log loaded.
      const of = loadedFalseAlertOf(wing, log, recording.meta.id);
      for (const [view, listed] of Object.entries(
        views(recording.events, apartment.residentId, recording.meta.startClockS, of),
      )) {
        for (const { event, marked } of listed) {
          expect(marked, `${apartment.id} ${view}: ${event.kind} at ${event.t} s`).toBe(
            scoredFalse(event),
          );
        }
        // Each view lists every room-node alert, so every false one is marked there.
        expect(listed.filter((l) => l.marked).length, `${apartment.id} ${view}`).toBe(
          summary?.falseAlerts,
        );
      }
    }
  });

  it("the care home's playback bar marks every false alert of the night, and no true alert", () => {
    const timeline = wingTimeline(wing);
    // The care home's page plays the wing, so the wing and its log are loaded.
    const of = loadedFalseAlertOf(wing, log, timeline.recordingId);
    const ticks = buildTicks(
      timeline.events,
      timeline.range.start,
      timeline.range.end,
      wing.meta.startClockS,
      of,
    );
    const events = timeline.events.filter((e) => e.kind !== 'StateChanged');
    expect(ticks.length).toBe(events.length);
    events.forEach((event, i) => {
      const tick = ticks[i];
      expect(tick?.falseAlert, `${event.kind} at ${event.t} s`).toBe(scoredFalse(event));
      // The false tick's mark and reason are in its bubble; no true tick has one.
      if (tick) expect(tickBubble(tick), `${event.kind} at ${event.t} s`).toBe(scoredFalse(event));
    });
    expect(ticks.filter((t) => t.falseAlert).length).toBe(wing.meta.acceptance?.falseAlerts);
    // Opened by the bar (the pointer or the thumb on it), the bubble shows.
    for (const tick of ticks.filter((t) => t.falseAlert)) {
      const html = renderToStaticMarkup(
        createElement(ScrubberTick, { tick, open: true, bubbleId: 'b' }),
      );
      expect(html).toMatch(/role="tooltip"[^>]*data-open="true"/);
    }
  });

  it('the false alerts that are episode headlines are the three named here, and no other', () => {
    // The top bar, the building's door labels and floor tint, and the cloud's
    // alarm views show an open episode's headline as the room node recorded
    // it. They show what the product recorded and never read the simulation's
    // scoring, so a headline the scoring calls false shows there unmarked, as
    // it would in a real home; the views that list alerts in the simulation
    // lens (the events list, the state timeline's markers, the playback bar)
    // mark it. Decided by the engineering review on 2026-11-25, when the showcase
    // night first made false alerts headlines. Each one is named here with the
    // scoring's reason, in the wing and in its apartment's recording; any
    // other one fails.
    const KNOWN = [
      {
        apt: 'apt-1',
        residentId: 'resident-1',
        kind: 'WalkingWithoutAid',
        t: 201.5,
        reason:
          'matches neither true walking-without-aid event (190.1 s, raised at 191.1 s; 321.3 s, missed)',
      },
      {
        apt: 'apt-3',
        residentId: 'resident-3',
        kind: 'WalkingWithoutAid',
        t: 350.9,
        reason:
          'matches neither true walking-without-aid event (340.1 s, raised at 341.1 s; 518.4 s, missed)',
      },
      {
        apt: 'apt-5',
        residentId: 'resident-5',
        kind: 'AidOutOfReach',
        t: 428.5,
        reason: "apartment 5's only reference alert is its bed-edge sitting (427.5 s)",
      },
    ] as const;
    const headlines = [
      ...homeEpisodes(wing).map((ep) => ({ ep, recordingId: wing.meta.id })),
      ...recordings.flatMap(({ recording }) =>
        (recording.episodes ?? []).map((ep) => ({ ep, recordingId: recording.meta.id })),
      ),
    ].flatMap(({ ep, recordingId }) =>
      ep.headlines.map((h) => ({
        recordingId,
        event: { ...h, source: ep.source, residentId: ep.residentId, message: '', state: null },
      })),
    );
    expect(headlines.length).toBeGreaterThan(0);
    const falseHeadlines = headlines
      .filter((h) => verdicts.of(h.recordingId, h.event) !== null)
      .map((h) => `${h.recordingId} ${h.event.residentId} ${h.event.kind} ${h.event.t}`)
      .sort();
    const named = KNOWN.flatMap((k) =>
      [wing.meta.id, `wing_night_${k.apt}`].map((id) => `${id} ${k.residentId} ${k.kind} ${k.t}`),
    ).sort();
    expect(KNOWN.every((k) => k.reason.length > 0)).toBe(true);
    expect(falseHeadlines).toEqual(named);
  });
});

/** The recording the app's feed plays on a cold deep link (data/config DEFAULT_RECORDING). */
const coldFeedId = DEFAULT_RECORDING.replace(/^recordings\//, '').replace(/\.json(\.gz)?$/, '');

describe("The Physics page's playback bar: the one exception", () => {
  // The Physics page plays only the app's feed. By the engineering review's decision
  // it fetches neither the wing nor the night log for the marks, so after a
  // cold deep link its bar shows the false alert unmarked. Once a page that
  // plays the wing has loaded it (the care home, a resident's view), the bar
  // is marked as everywhere else (the views test above, wing loaded).
  it('on a cold deep link it shows no mark and fetches nothing', () => {
    const cold = recordings.find((r) => r.recording.meta.id === coldFeedId);
    expect(cold, coldFeedId).toBeDefined();
    if (!cold) return;
    const fetches = vi.fn();
    vi.stubGlobal('fetch', fetches);
    try {
      const { recording } = cold;
      const ticks = buildTicks(
        recording.events,
        0,
        (recording.events[recording.events.length - 1]?.t ?? 0) + 1,
        recording.meta.startClockS,
        loadedFalseAlertOf(
          useWingStore.getState().wing,
          useNightLogStore.getState().log,
          recording.meta.id,
        ),
      );
      // The scoring does count false alerts on this recording: they show unmarked.
      expect(recording.events.filter(scoredFalse).length).toBe(
        wing.summaries.find((s) => s.apartmentId === cold.apartment.id)?.falseAlerts,
      );
      expect(ticks.filter((t) => t.falseAlert || t.title.includes('False alert'))).toEqual([]);
      expect(fetches).not.toHaveBeenCalled();
      expect([useWingStore.getState().status, useNightLogStore.getState().status]).toEqual([
        'idle',
        'idle',
      ]);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('the playback bar and the marks load nothing themselves', async () => {
    const loading: string[] = [];
    for (const rel of [
      'dashboard/playback/Scrubber.tsx',
      'dashboard/playback/scrubberTicks.ts',
      'dashboard/alarms/falseAlertMarks.ts',
    ]) {
      if (/\.load\(|\bfetch\(|\buseWing\(/.test(await readFile(join(SRC, rel), 'utf8')))
        loading.push(rel);
    }
    expect(loading).toEqual([]);
  });
});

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

/** Files that name an event's kind without listing the alerts of a recording. */
const LISTS_NO_ALERTS: Record<string, string> = {
  'dashboard/alarms/severity.ts': 'defines the labels',
  'app/TopBar.tsx': "shows the open episode's headline (no false alert is one: the test above)",
  'scene/home/HomeLabels.tsx':
    "shows the open episode's headline (no false alert is one: the test above)",
  'pages/tenants/StaffAppPage.tsx':
    "the product's staff app: the cloud's alarm headlines, never the simulation",
  'pages/tenants/site/SiteNow.tsx':
    "the product's site cards: the cloud's alarm headlines, never the simulation",
  'scene/tenant/careHomes.ts':
    "the product's care-home tiles: the cloud's alarm headlines, never the simulation",
};

/** What a view that marks false alerts uses (dashboard/alarms/falseAlertMarks). */
const MARKS = /\b(FalseAlertOf|FalseAlertMark|useFalseAlertOf|falseAlertMark)\b/;
/** What reads the simulation's check (an import of the verdict, the night log or the marks). */
const SIMULATION_CHECK = /(data\/home\/(falseAlerts|nightLog)|alarms\/falseAlertMarks)'/;

describe("The night's false alerts: which views mark them", () => {
  it('every file that names an event kind marks false alerts, or lists no alerts', async () => {
    const missing: string[] = [];
    for (const path of await sourceFiles(SRC)) {
      const text = await readFile(path, 'utf8');
      const rel = relative(SRC, path);
      if (/\bEVENT_KIND_LABEL\b/.test(text) && !MARKS.test(text) && !(rel in LISTS_NO_ALERTS))
        missing.push(rel);
    }
    expect(missing).toEqual([]);
  });

  it("the product's views (the cloud's) never read the simulation's check", async () => {
    const reading: string[] = [];
    for (const path of await sourceFiles(SRC)) {
      const rel = relative(SRC, path);
      if (!/^(pages\/tenants|scene\/tenant)\//.test(rel)) continue;
      if (SIMULATION_CHECK.test(await readFile(path, 'utf8'))) reading.push(rel);
    }
    expect(reading).toEqual([]);
  });
});
