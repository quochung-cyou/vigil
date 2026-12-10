/**
 * The apartment as an architectural cutaway model: base slab, floors, walls
 * cut down toward the camera, window and door trim, and the furniture.
 *
 * Draw-call budget: the slab, floors and static furniture are one static
 * batch (a handful of merged meshes per material, built once per layout);
 * walls are two instanced meshes; each opening's frame is one merged mesh.
 * Furniture that moves (the walker), is re-shaped by the cutaway (tall
 * pieces) or toggles (detection boxes) marks itself `noBatch` and is drawn
 * as it is.
 */
import { useMemo } from 'react';
import type { Layout } from '@/data/contract';
import { FurnitureItem } from '@/scene/furniture/FurnitureItem';
import { StaticBatch } from '@/scene/parts/batch';
import { Floor } from './Floor';
import { Opening } from './Opening';
import { Slab } from './Slab';
import { Walls } from './Walls';

// Triangle accounting categories (scene/parts/batch/sceneStats).
const STATS_FLOORS = { statsCategory: 'floors' };
const STATS_WALLS = { statsCategory: 'walls' };
const STATS_OPENINGS = { statsCategory: 'openings' };

export interface ApartmentProps {
  layout: Layout;
  showDetections: boolean;
}

export function Apartment({ layout, showDetections }: ApartmentProps) {
  const cuts = useMemo(() => new Map<string, number>(), []);
  return (
    <group>
      <StaticBatch version={layout}>
        <group userData={STATS_FLOORS}>
          <Slab rooms={layout.rooms} />
          <Floor rooms={layout.rooms} />
        </group>
        {layout.furniture.map((item) => (
          <FurnitureItem
            key={item.id}
            item={item}
            layout={layout}
            showDetection={showDetections}
            cuts={cuts}
          />
        ))}
      </StaticBatch>
      <group userData={STATS_WALLS}>
        <Walls layout={layout} cuts={cuts} />
      </group>
      <group userData={STATS_OPENINGS}>
        {layout.openings.map((o) => {
          const wall = layout.walls.find((w) => w.id === o.wallId);
          return wall ? <Opening key={o.id} opening={o} wall={wall} layout={layout} cuts={cuts} /> : null;
        })}
      </group>
    </group>
  );
}
