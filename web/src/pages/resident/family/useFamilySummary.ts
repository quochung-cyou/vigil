import { useMemo } from 'react';
import type { DayRecording, ResidentDay } from '@/data/contract';
import { familyNight, nightWindow } from '@/dashboard/family/familyNight';
import type { FamilySummary } from '@/dashboard/family/familySummary';
import { formatClock } from '@/lib/format';

export interface FamilyPeriod {
  summary: FamilySummary;
  /** "Last night · 21:00–07:00": the one period every number on the page covers. */
  label: string;
}

/**
 * The resident's night from the day file, with the Day page's definitions
 * (audit A-10). One period for the whole page, never mixed with the 10 Hz
 * episode's minutes.
 */
export function useFamilySummary(day: DayRecording, resident: ResidentDay): FamilyPeriod {
  return useMemo(() => {
    const w = nightWindow(resident);
    return {
      summary: familyNight(day, resident),
      label: `Last night · ${formatClock(w.startS, false)}–${formatClock(w.endS, false)}`,
    };
  }, [day, resident]);
}
