/**
 * The apartment chosen from a tile or a click is outlined room by room in a
 * cool blue (never an alarm colour), drawn over the model (no depth test) so
 * the footprint reads as one selection, not as lines broken by walls. In
 * "follow alarms" the alarm's own outline marks the room (WingAlarms). One
 * outline per apartment stays mounted (compiled once); choosing an apartment
 * only switches which one is visible.
 */
import { useFrame } from '@react-three/fiber';
import { memo, useMemo, useRef } from 'react';
import { Color, type Group } from 'three';
import type { WingRecording } from '@/data/contract';
import { apartmentPolygons } from '@/data/home/wingDerive';
import { useWingViewStore } from '@/data/home/wingViewStore';
import { toScene } from '@/scene/coords';
import { GLOW, PALETTE } from '@/scene/materials/palette';
import { FatLine } from '@/scene/parts/lines';

const LIFT_M = 0.025;
const COLOR = new Color(PALETTE.sensor).multiplyScalar(GLOW.subtle);

export const ApartmentHighlight = memo(function ApartmentHighlight({
  wing,
}: {
  wing: WingRecording;
}) {
  const polygons = useMemo(() => apartmentPolygons(wing), [wing]);
  const groups = useRef(new Map<string, Group | null>());
  useFrame(() => {
    const view = useWingViewStore.getState();
    const shown = view.mode === 'apartment' ? view.apartmentId : null;
    for (const [id, g] of groups.current) if (g) g.visible = id === shown;
  });
  return (
    <group>
      {wing.apartments.map((apt) => (
        <group
          key={apt.id}
          visible={false}
          ref={(el) => {
            groups.current.set(apt.id, el);
          }}
        >
          {(polygons.get(apt.id) ?? []).map((poly, i) => (
            <FatLine
              key={i}
              points={[...poly, poly[0] ?? [0, 0]].map((p) => toScene(p, LIFT_M))}
              color={COLOR}
              lineWidth={1.6}
              toneMapped={false}
              transparent
              opacity={0.85}
              depthTest={false}
              renderOrder={6}
            />
          ))}
        </group>
      ))}
    </group>
  );
});
