/**
 * The day file's part for one apartment, only when the day was assembled
 * from exactly the recording the resident view plays: its frames entry
 * names that apartment's recording by the same sha256 the care home's wing
 * pins (docs/SITE_MAP.md: one run, one clock). Any other day file, from
 * another run or from before the frames were recorded, gives nothing: the
 * view never puts another run's day on this run's clock.
 */
import type { DayFrames, DayRecording, ResidentDay, WingApartment } from '@/data/contract';

export interface DayOfRun {
  resident: ResidentDay;
  frames: DayFrames;
  /** Day clock (seconds after the day's midnight) of the recording's t = 0; below 0 the evening before. */
  startClockS: number;
}

export function dayOfRun(day: DayRecording, apartment: WingApartment): DayOfRun | null {
  const sha = apartment.recordingSha256;
  if (!sha) return null;
  const frames = (day.frames ?? []).find((f) => f.apartmentId === apartment.id);
  if (!frames || frames.sha256 !== sha) return null;
  const resident = day.residents.find((r) => r.info.id === apartment.residentId);
  if (!resident) return null;
  return { resident, frames, startClockS: frames.startClockS };
}
