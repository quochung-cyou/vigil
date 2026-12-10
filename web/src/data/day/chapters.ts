/**
 * Chapter markers for the 24-hour ribbon, derived from the day: the detailed
 * episodes (watchable), staff visits by kind, robot activity, and raised
 * alerts and alarms. Pure.
 */
import type { DayRecording, RobotMode, Severity, VisitKind } from '@/data/contract';

export type ChapterKind = 'episode' | 'visit' | 'robot' | 'alarm';

export interface Chapter {
  id: string;
  kind: ChapterKind;
  /** Seconds after midnight. */
  startS: number;
  endS: number;
  label: string;
  residentId: string;
  /** For episodes: the episode id (opens the 10 Hz twin). */
  episodeId?: string;
  severity?: Severity;
  /** For robot chapters: the mission mode (help = Responding, or FetchingAid in recordings made
   *  before walker delivery was descoped on 2026-11-15). */
  robotMode?: RobotMode;
}

/** The robot came to the resident (or, in a recording made before walker delivery was descoped
 *  on 2026-11-15, ran its walker errand). */
export function isRobotHelp(c: Chapter): boolean {
  return c.kind === 'robot' && (c.robotMode === 'FetchingAid' || c.robotMode === 'Responding');
}

const VISIT_LABEL: Record<VisitKind, string> = {
  Routine: 'Staff round',
  Medication: 'Medication',
  Meal: 'Meal',
  Hygiene: 'Morning care',
  AlarmResponse: 'Alarm response',
  Family: 'Family visit',
};

export function visitLabel(kind: VisitKind): string {
  return VISIT_LABEL[kind];
}

/** All chapters for one resident (or everyone), ascending by start. */
export function dayChapters(day: DayRecording, residentId?: string): Chapter[] {
  const mine = (id: string) => residentId === undefined || id === residentId;
  const chapters: Chapter[] = [
    ...day.episodes
      .filter((e) => mine(e.residentId))
      .map((e) => ({
        id: `ep-${e.id}`,
        kind: 'episode' as const,
        startS: e.startClockS,
        endS: e.startClockS + e.durationS,
        label: e.title,
        residentId: e.residentId,
        episodeId: e.id,
      })),
    ...day.visits
      .filter((v) => mine(v.residentId))
      .map((v, i) => ({
        id: `visit-${i}`,
        kind: 'visit' as const,
        startS: v.startS,
        endS: v.endS,
        label: VISIT_LABEL[v.kind],
        residentId: v.residentId,
      })),
    ...day.robot
      .filter((a) => mine(a.residentId) && a.mode !== 'Docked')
      .map((a, i) => ({
        id: `robot-${i}`,
        kind: 'robot' as const,
        startS: a.startS,
        endS: a.endS,
        label: a.note,
        residentId: a.residentId,
        robotMode: a.mode,
      })),
    ...day.residents
      .filter((r) => mine(r.info.id))
      .flatMap((r) =>
        r.events
          .filter((e) => e.severity !== 'Info')
          .map((e, i) => ({
            id: `alarm-${r.info.id}-${i}`,
            kind: 'alarm' as const,
            startS: e.t,
            endS: e.t,
            label: e.message,
            residentId: r.info.id,
            severity: e.severity,
          })),
      ),
  ];
  return chapters.sort((a, b) => a.startS - b.startS);
}
