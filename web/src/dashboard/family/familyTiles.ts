/**
 * The family summary as a few large tiles: a pictogram, one number, a few
 * words. Pure so the wording can be tested; the component only lays it out.
 */
import type { PersonState } from '@/data/contract';
import { formatNumber } from '@/lib/format';
import type { IconName } from '@/ui/icons/glyphs';
import type { FamilySummary } from './familySummary';

export type TileGlyph = { kind: 'state'; state: PersonState } | { kind: 'icon'; name: IconName };

export interface FamilyTile {
  id: string;
  glyph: TileGlyph;
  value: string;
  unit?: string;
  label: string;
  /** One line shown on hover, never required to understand the tile. */
  hint: string;
  /** The value is a simulated carer's response time: the timing note goes under it (audit C-09). */
  staffTiming?: true;
}

/** "49 s", "12 min", "7 h 10 min": rounded the way people say durations. */
export function friendlyDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s} s`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  const rest = m % 60;
  return rest ? `${h} h ${rest} min` : `${h} h`;
}

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

export function familyTiles(s: FamilySummary): FamilyTile[] {
  const tiles: FamilyTile[] = [
    s.asleepS !== null
      ? {
          id: 'rest',
          glyph: { kind: 'state', state: 'LyingInBed' },
          value: friendlyDuration(s.asleepS),
          label: 'Asleep',
          hint: `Asleep, out of ${friendlyDuration(s.inBedS)} in bed`,
        }
      : {
          id: 'rest',
          glyph: { kind: 'state', state: 'LyingInBed' },
          value: friendlyDuration(s.restingS),
          label: 'Resting in bed',
          hint: `Lying in bed, out of ${friendlyDuration(s.coveredS)} recorded`,
        },
    {
      id: 'walks',
      glyph: { kind: 'state', state: 'WalkingWithAid' },
      value: String(s.bedExits),
      label: plural(s.bedExits, 'Night-time walk', 'Night-time walks'),
      hint: 'Times out of bed at night',
    },
    {
      id: 'robot',
      glyph: { kind: 'icon', name: 'robot' },
      value: String(s.robotHelps),
      label: 'Robot helped',
      hint: 'Came to check',
    },
    {
      id: 'staff',
      glyph: { kind: 'icon', name: 'heart' },
      value: String(s.staffVisits),
      label: plural(s.staffVisits, 'Staff visit', 'Staff visits'),
      hint: 'A carer came to the room',
    },
  ];
  if (s.breathing) {
    tiles.push({
      id: 'breathing',
      glyph: { kind: 'icon', name: 'physics' },
      value: `${formatNumber(s.breathing.minBpm, 0)}–${formatNumber(s.breathing.maxBpm, 0)}`,
      unit: '/min',
      label: 'Breathing',
      hint:
        s.coverage === 'night'
          ? "Range while asleep: the radar's estimate, without touching (simulated radar in this recording)"
          : "The radar's estimate, without touching (simulated radar in this recording)",
    });
  }
  if (s.falls > 0) {
    const arrived = s.fallHelpS !== null;
    tiles.push({
      id: 'fall',
      glyph: { kind: 'state', state: 'LyingOnFloor' },
      value: arrived ? friendlyDuration(s.fallHelpS ?? 0) : '…',
      label: arrived ? 'Until a carer was there' : 'Carer on the way',
      hint: plural(s.falls, 'After the fall', `After ${s.falls} falls`),
      ...(arrived ? { staffTiming: true as const } : {}),
    });
  }
  return tiles;
}
