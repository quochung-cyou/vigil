import { FatLine } from '@/scene/parts/lines';
import { useMemo } from 'react';
import { AdditiveBlending, ShapeGeometry } from 'three';
import type { Zone } from '@/data/contract';
import { polygonShape } from '@/scene/apartment/shapes';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { PALETTE } from '@/scene/materials/palette';

const LIFT = 0.008;

function ZoneArea({ zone }: { zone: Zone }) {
  const geometry = useMemo(() => new ShapeGeometry(polygonShape(zone.polygon)), [zone.polygon]);
  const color = PALETTE.zone[zone.kind];
  const outline = [...zone.polygon, zone.polygon[0] ?? [0, 0]].map((p) => toScene(p, LIFT));
  return (
    <group>
      <mesh geometry={geometry} rotation={FLOOR_ROTATION} position={[0, LIFT, 0]} renderOrder={1}>
        <meshBasicMaterial
          color={color}
          transparent
          opacity={0.07}
          depthWrite={false}
          blending={AdditiveBlending}
          toneMapped={false}
        />
      </mesh>
      <FatLine
        points={outline}
        color={color}
        lineWidth={1}
        transparent
        opacity={0.55}
        dashed
        dashSize={0.08}
        gapSize={0.06}
      />
    </group>
  );
}

/** Alarm zones on the floor (bed exit, bathroom door, apartment exit): subtle, dashed. */
export function Zones({ zones }: { zones: readonly Zone[] }) {
  return (
    <group>
      {zones.map((z) => (
        <ZoneArea key={z.id} zone={z} />
      ))}
    </group>
  );
}
