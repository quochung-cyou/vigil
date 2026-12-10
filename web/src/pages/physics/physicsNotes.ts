/**
 * `RecordingMeta.physicsNotes` are sentences like "Radar: A121 60 GHz …".
 * The page shows the part before the colon as a chip and keeps the rest for
 * the hover popover, so the page itself carries no paragraphs.
 */
import type { IconName } from '@/ui/icons/glyphs';

export interface PhysicsNote {
  label: string;
  detail: string;
  icon: IconName;
}

const ICONS: readonly [RegExp, IconName][] = [
  [/radar|lidar/i, 'sensor'],
  [/robot/i, 'robot'],
  [/alarm/i, 'bell'],
  [/resident|staff|people/i, 'resident'],
  [/perception|camera/i, 'eye'],
];

export function noteIcon(label: string): IconName {
  return ICONS.find(([re]) => re.test(label))?.[1] ?? 'info';
}

export function parseNote(note: string): PhysicsNote {
  const colon = note.indexOf(':');
  const label = (colon > 0 ? note.slice(0, colon) : note).trim();
  const detail = colon > 0 ? note.slice(colon + 1).trim() : '';
  return { label, detail, icon: noteIcon(label) };
}
