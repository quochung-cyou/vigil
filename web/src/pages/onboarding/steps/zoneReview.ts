/**
 * The map review's rules, as the cloud holds them (vigil-cloud zones.rs,
 * ledger N-22): every zone of a draft map starts undecided and is kept or
 * rejected one by one, so confirming without looking keeps nothing; the map
 * is confirmed with both lists; and a zone's floor polygon is typed as
 * points in the map frame, metres. The cloud refuses a confirmation with
 * any zone undecided and a polygon it cannot use, whatever this page sends.
 */
import type { ConfirmMapRequest, EditZoneRequest, ZoneView } from '@/data/contract';

export type Decision = 'keep' | 'reject';

/** Staff's decisions so far, by zone id; none at the start. */
export type Decisions = ReadonlyMap<string, Decision>;

/** The zones still without a decision. */
export function undecided(zones: readonly ZoneView[], d: Decisions): ZoneView[] {
  return zones.filter((z) => !d.has(z.id));
}

/**
 * The confirmation once every zone is decided (`ConfirmMapRequest`: the
 * kept zones and the rejected ones), else null.
 */
export function confirmation(zones: readonly ZoneView[], d: Decisions): ConfirmMapRequest | null {
  if (undecided(zones, d).length > 0) return null;
  return {
    zoneIds: zones.filter((z) => d.get(z.id) === 'keep').map((z) => z.id),
    rejectedZoneIds: zones.filter((z) => d.get(z.id) === 'reject').map((z) => z.id),
  };
}

/** `d` with zone `id` decided (or undecided again with null, as after its shape changed). */
export function decide(d: Decisions, id: string, to: Decision | null): Map<string, Decision> {
  const out = new Map(d);
  if (to === null) out.delete(id);
  else out.set(id, to);
  return out;
}

/** A polygon as typed: one point "x, y" per line, metres. */
export function polygonText(p: EditZoneRequest['polygon']): string {
  return p.map(([x, y]) => `${x}, ${y}`).join('\n');
}

/**
 * Typed points back to a polygon: one "x, y" (or "x y") per line, at least
 * three, every number finite; else what is wrong, in words.
 */
export function parsePolygon(text: string): EditZoneRequest['polygon'] | string {
  const lines = text
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l.length > 0);
  const points: [number, number][] = [];
  for (const [i, line] of lines.entries()) {
    const parts = line.split(/[\s,;]+/).filter((s) => s.length > 0);
    const [x, y] = parts.map(Number);
    if (
      parts.length !== 2 ||
      x === undefined ||
      y === undefined ||
      !Number.isFinite(x) ||
      !Number.isFinite(y)
    ) {
      return `Line ${i + 1} is not a point: write it as x, y in metres.`;
    }
    points.push([x, y]);
  }
  if (points.length < 3) return 'A zone needs at least 3 points, one per line.';
  return points;
}
