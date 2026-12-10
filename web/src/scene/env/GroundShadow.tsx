import { useMemo } from 'react';
import type { Layout } from '@/data/contract';
import { boundsCenter, boundsOf } from '@/lib/geometry2d';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { radialGlowTexture } from '@/scene/materials/textures';

/** A soft dark pool under the floating model, so it sits in space rather than on a plane. */
export function GroundShadow({ layout, depth = 0.6 }: { layout: Layout; depth?: number }) {
  const { center, w, h } = useMemo(() => {
    const b = boundsOf(layout.rooms.flatMap((r) => r.polygon));
    return { center: boundsCenter(b), w: b.maxX - b.minX, h: b.maxY - b.minY };
  }, [layout]);
  return (
    <mesh position={toScene(center, -depth)} rotation={FLOOR_ROTATION} renderOrder={-1}>
      <planeGeometry args={[w * 1.9, h * 2.2]} />
      <meshBasicMaterial
        map={radialGlowTexture()}
        color="#000000"
        transparent
        opacity={0.85}
        depthWrite={false}
        toneMapped={false}
      />
    </mesh>
  );
}
