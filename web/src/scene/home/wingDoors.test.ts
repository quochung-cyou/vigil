/**
 * The wing overview draws the bathroom door leaves from the wing frame's
 * `doors` through the apartment Opening's own path: the wing frame sampled
 * at the playback time (sampleWingFrame, door angles lerped), the wing
 * provider's door source (wingDoors), and `leafFromDoors` on the layout as
 * the overview draws it (withoutMovables, withEnclosedVoids), by the wing
 * layout's `apt-N/` opening ids. A wing file without doors draws none.
 */
import { describe, expect, it } from 'vitest';
import { DOOR_LEAF_CASES, type Layout, type WingFrame } from '@/data/contract';
import { sampleWingFrame } from '@/data/home/wingFrames';
import { leafBox, leafFromDoors } from '@/scene/apartment/doorLeaf';
import { wingDoors } from '@/scene/frame/doorsContext';
import { withoutMovables } from './wingAdapters';
import { withEnclosedVoids } from './wingVoids';

/** One apartment's layout as the wing places it: every id under `apt/` (vigil-wing layout.rs `place_layout`). */
function inWing(layout: Layout, apt: string): Layout {
  const id = (s: string) => `${apt}/${s}`;
  return {
    ...layout,
    rooms: layout.rooms.map((r) => ({ ...r, id: id(r.id) })),
    walls: layout.walls.map((w) => ({ ...w, id: id(w.id) })),
    openings: layout.openings.map((o) => ({
      ...o,
      id: id(o.id),
      wallId: id(o.wallId),
      ...(o.leaf ? { leaf: { ...o.leaf, swingsInto: id(o.leaf.swingsInto) } } : {}),
    })),
  };
}

function wingFrame(t: number, doors?: WingFrame['doors']): WingFrame {
  return { t, people: [], robots: [], objects: [], ...(doors ? { doors } : {}) };
}

describe('the wing overview door leaf', () => {
  const apartment = (DOOR_LEAF_CASES.layouts as Record<string, unknown>)['north-end-left'] as Layout;
  const drawn = withEnclosedVoids(withoutMovables(inWing(apartment, 'apt-1')));

  it('is drawn from the sampled wing frame doors, where the apartment leaf is', () => {
    const frames = [
      wingFrame(0, [{ id: 'apt-1/d', openRad: Math.PI / 2 }]),
      wingFrame(0.5, [{ id: 'apt-1/d', openRad: 0 }]),
    ];
    const wing = sampleWingFrame(frames, 0.25);
    const box = leafFromDoors(drawn, 'apt-1/d', wingDoors(wing));
    expect(box).not.toBeNull();
    expect(box).toEqual(leafBox(drawn, 'apt-1/d', Math.PI / 4));
    // The same geometry as the apartment's own leaf at that angle.
    const own = leafBox(apartment, 'd', Math.PI / 4);
    expect(box?.centre[0]).toBeCloseTo(own?.centre[0] ?? NaN, 9);
    expect(box?.centre[1]).toBeCloseTo(own?.centre[1] ?? NaN, 9);
    expect(box?.yawRad).toBeCloseTo(own?.yawRad ?? NaN, 9);
  });

  it('is not drawn from a wing frame without doors, or for another opening', () => {
    const none = sampleWingFrame([wingFrame(0), wingFrame(0.5)], 0.25);
    expect(wingDoors(none)).toBeUndefined();
    expect(leafFromDoors(drawn, 'apt-1/d', wingDoors(none))).toBeNull();
    const other = wingFrame(0, [{ id: 'apt-2/d', openRad: 0 }]);
    expect(leafFromDoors(drawn, 'apt-1/d', wingDoors(other))).toBeNull();
  });
});
