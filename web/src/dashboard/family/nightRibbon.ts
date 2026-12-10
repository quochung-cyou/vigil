/**
 * The resident's night as one ribbon for the Family page (visual audit item
 * 13): the night window of the day file, from its start to its end, coloured
 * by activity with the Day page's palette and rules (protected activities
 * never folded, drawn at least a few minutes wide), with pins where a carer
 * came, where the robot helped and where a fall began. Pure.
 */
import type { DayRecording, ResidentDay } from '@/data/contract';
import {
  type Activity,
  activityOf,
  isProtected,
  PROTECTED_ACTIVITIES,
} from '@/scene/day/ringModel';
import { intoWindow, nightWindow, windowLength } from './familyNight';

export interface RibbonPiece {
  activity: Activity;
  /** Fractions of the night, 0..1. */
  from: number;
  to: number;
}

export type RibbonPinKind = 'visit' | 'robot' | 'fall';

export interface RibbonPin {
  kind: RibbonPinKind;
  /** Fraction of the night, 0..1. */
  at: number;
  /** Day clock of the pin, seconds after midnight. */
  clockS: number;
}

export interface NightRibbon {
  pieces: RibbonPiece[];
  pins: RibbonPin[];
  startS: number;
  endS: number;
}

/** Smallest drawn share of a protected piece [D]: 1 % of the night, about 6 minutes of 10 h. */
export const MIN_PROTECTED_SHARE = 0.01;
/** Pieces shorter than this share fold into the previous one unless protected [D]. */
export const MIN_SHARE = 0.004;

export function nightRibbon(day: DayRecording, resident: ResidentDay): NightRibbon {
  const w = nightWindow(resident);
  const len = windowLength(w);
  const raw: RibbonPiece[] = [];
  // Each span's part inside the window, on the night's own axis.
  for (const s of resident.timeline) {
    const activity = activityOf(s);
    const parts: [number, number][] =
      w.startS <= w.endS
        ? [[Math.max(s.startS, w.startS), Math.min(s.endS, w.endS)]]
        : [
            [Math.max(s.startS, w.startS), s.endS],
            [s.startS, Math.min(s.endS, w.endS)],
          ];
    for (const [a, b] of parts) {
      if (b <= a) continue;
      const from = intoWindow(w, a);
      if (from === null) continue;
      raw.push({ activity, from: from / len, to: (from + (b - a)) / len });
    }
  }
  raw.sort((x, y) => x.from - y.from);
  const pieces: RibbonPiece[] = [];
  for (const p of raw) {
    const prev = pieces[pieces.length - 1];
    const short = p.to - p.from < MIN_SHARE;
    if (
      prev &&
      (prev.activity === p.activity ||
        (short && !isProtected(p.activity) && !isProtected(prev.activity)))
    ) {
      prev.to = p.to;
      continue;
    }
    pieces.push({ ...p });
  }
  const id = resident.info.id;
  const pin = (kind: RibbonPinKind, clockS: number): RibbonPin | null => {
    const into = intoWindow(w, clockS);
    return into === null ? null : { kind, at: into / len, clockS };
  };
  const pins = [
    ...day.visits.filter((v) => v.residentId === id).map((v) => pin('visit', v.startS)),
    ...day.robot
      .filter((a) => a.residentId === id && (a.mode === 'FetchingAid' || a.mode === 'Responding'))
      .map((a) => pin('robot', a.startS)),
    ...resident.events.filter((e) => e.kind === 'Fall').map((e) => pin('fall', e.t)),
  ].filter((p): p is RibbonPin => p !== null);
  pins.sort((a, b) => a.at - b.at);
  return { pieces, pins, startS: w.startS, endS: w.endS };
}

/** The drawn extent of a piece: protected pieces widened about their centre to stay visible. */
export function drawnShare(p: RibbonPiece): { from: number; to: number } {
  const len = p.to - p.from;
  if (!PROTECTED_ACTIVITIES.has(p.activity) || len >= MIN_PROTECTED_SHARE) return p;
  const mid = (p.from + p.to) / 2;
  return {
    from: Math.max(0, mid - MIN_PROTECTED_SHARE / 2),
    to: Math.min(1, mid + MIN_PROTECTED_SHARE / 2),
  };
}
