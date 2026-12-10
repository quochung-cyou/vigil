/**
 * The playback bar's event ticks: one per event (state changes left out),
 * placed along the range, coloured by tone, named in `title`. A false alert
 * (the night's scoring, simulation lens) is drawn hollow and says so, with
 * the reason. The bar's range input lies over the ticks, so a tick gets no
 * hover of its own: `falseTickNear` finds the false tick the pointer over the
 * input, or its thumb, is on, and the bar opens its reason in a bubble.
 */
import type { CareEvent } from '@/data/contract';
import { formatRecordingClock } from '@/lib/format';
import { toneColor } from '@/ui/status';
import { shownMessage } from '@/dashboard/alarms/eventMessage';
import type { FalseAlertOf } from '@/dashboard/alarms/falseAlertMarks';
import { EVENT_KIND_LABEL, eventTone } from '@/dashboard/alarms/severity';

export interface Tick {
  key: string;
  left: number;
  color: string;
  title: string;
  major: boolean;
  falseAlert: boolean;
}

export function buildTicks(
  events: readonly CareEvent[],
  start: number,
  end: number,
  clock: number,
  falseAlertOf: FalseAlertOf,
): Tick[] {
  const span = end - start;
  if (span <= 0) return [];
  return events
    .filter((e) => e.kind !== 'StateChanged')
    .map((e, i) => {
      const tone = eventTone(e);
      const f = falseAlertOf(e);
      const named = `${formatRecordingClock(clock, e.t)} · ${EVENT_KIND_LABEL[e.kind]}: ${shownMessage(e.message)}`;
      return {
        key: `${e.t}-${e.kind}-${i}`,
        left: ((e.t - start) / span) * 100,
        color: tone === 'neutral' ? 'var(--ink-muted)' : toneColor(tone),
        title: f ? `${named} · ${f.mark}. ${f.reason}` : named,
        major: e.severity !== 'Info',
        falseAlert: f !== null,
      };
    });
}

/** A false alert's tick, px across (PlaybackBar.module.css .tick[data-false-alert]). */
export const FALSE_TICK_PX = 6;

/**
 * The ticks as the bar draws them on a track `trackWidthPx` wide: false alert ticks closer
 * than FALSE_TICK_PX overlap, so each run of them is drawn as one, at the first one's place,
 * its bubble naming each in turn, one a line (#259: on the care home's night two false alerts
 * a second apart lay on the same pixels, and the pointer could open only the first one's
 * reason). The other ticks stay as they are; all go in order across. Before the track has a
 * width, all stay as they are.
 */
export function drawnTicks(ticks: readonly Tick[], trackWidthPx: number): Tick[] {
  if (!(trackWidthPx > 0)) return [...ticks];
  const out: Tick[] = [];
  let last: Tick | null = null;
  for (const tick of [...ticks].sort((a, b) => a.left - b.left)) {
    if (!tick.falseAlert) {
      out.push(tick);
      continue;
    }
    if (last && ((tick.left - last.left) / 100) * trackWidthPx < FALSE_TICK_PX) {
      const merged: Tick = {
        ...last,
        title: `${last.title}\n${tick.title}`,
        major: last.major || tick.major,
      };
      out[out.indexOf(last)] = merged;
      last = merged;
      continue;
    }
    out.push(tick);
    last = tick;
  }
  return out;
}

/**
 * The false-alert tick within `radiusPx` of a point on the track (`fraction`
 * of its width, 0 to 1), the nearest if several are; null if none is, or
 * before the track has a width.
 */
export function falseTickNear(
  ticks: readonly Tick[],
  fraction: number,
  trackWidthPx: number,
  radiusPx = 6,
): Tick | null {
  if (!(trackWidthPx > 0)) return null;
  let near: Tick | null = null;
  let nearPx = Infinity;
  for (const tick of ticks) {
    if (!tick.falseAlert) continue;
    const px = Math.abs(tick.left / 100 - fraction) * trackWidthPx;
    if (px <= radiusPx && px < nearPx) {
      near = tick;
      nearPx = px;
    }
  }
  return near;
}
