/**
 * The day around the resident view's apartment (passed as the apartment
 * scene's children, docs/SITE_MAP.md): the 24-hour ring of the resident's
 * activity, the chapter pins on it, the sun and moon, and the walked-heat
 * floor. The apartment, the people, the robot and the walking aid are the
 * apartment scene's; the clock is the view's playback (onPick seeks it).
 */
import { useMemo } from 'react';
import type { DayRecording, Layout, ResidentDay } from '@/data/contract';
import { dayChapters } from '@/data/day/chapters';
import { preferredAzimuth } from '@/scene/camera/cameraMath';
import { ChapterPins } from './ChapterPins';
import { DayRing } from './DayRing';
import { dialGeometry } from './dialGeometry';
import { midnightForCamera } from './ringModel';
import { SunMoon } from './SunMoon';
import { WalkHeatFloor } from './WalkHeatFloor';

export interface DayDialProps {
  day: DayRecording;
  resident: ResidentDay;
  /** The apartment the dial surrounds (the feed's layout). */
  layout: Layout;
  /** A pick on the ring at a day-clock time. */
  onPick: (clockS: number) => void;
}

export function DayDial({ day, resident, layout, onPick }: DayDialProps) {
  const { center, radius } = useMemo(() => dialGeometry(layout), [layout]);
  const chapters = useMemo(() => dayChapters(day, resident.info.id), [day, resident.info.id]);
  const midnight = useMemo(() => midnightForCamera(preferredAzimuth(layout)), [layout]);
  return (
    <>
      <DayRing
        center={center}
        radius={radius}
        timeline={resident.timeline}
        midnight={midnight}
        onPick={onPick}
      />
      <ChapterPins
        chapters={chapters}
        center={center}
        radius={radius}
        midnight={midnight}
        onPick={onPick}
      />
      <SunMoon center={center} radius={radius + 1.2} height={3.2} />
      <WalkHeatFloor layout={layout} residentId={resident.info.id} />
    </>
  );
}
