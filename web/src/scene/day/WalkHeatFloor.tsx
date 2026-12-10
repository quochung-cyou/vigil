/**
 * The day's walked metres as a warm glow on the floor (visual audit, Day),
 * from the apartment's day frames in the app's feed. One texture, built once
 * when the frames load and disposed with the component; nothing per frame.
 */
import { useEffect, useMemo } from 'react';
import { AdditiveBlending, DataTexture, LinearFilter, RGBAFormat } from 'three';
import type { Layout } from '@/data/contract';
import { useFeedStore } from '@/data/store/feedStore';
import { FLOOR_ROTATION, toScene } from '@/scene/coords';
import { CELL_M, walkHeat } from './walkHeat';

/** The glow's colour [D]: the Day palette's warm walking tone. */
const RGB = [255, 170, 80] as const;

export function WalkHeatFloor({ layout, residentId }: { layout: Layout; residentId: string }) {
  const feed = useFeedStore((s) => s.feed);
  const frames = feed?.frames;
  const heat = useMemo(
    () => (frames && frames.length > 1 ? walkHeat(frames, layout, residentId) : null),
    [frames, layout, residentId],
  );
  const texture = useMemo(() => {
    if (!heat || heat.totalM <= 0) return null;
    const max = heat.metres.reduce((m, v) => Math.max(m, v), 0);
    const data = new Uint8Array(heat.cols * heat.rows * 4);
    heat.metres.forEach((v, i) => {
      // Square-root scale so a single crossing still shows beside the well-worn path.
      const a = max > 0 ? Math.sqrt(v / max) : 0;
      data.set([RGB[0], RGB[1], RGB[2], Math.round(a * 200)], i * 4);
    });
    const t = new DataTexture(data, heat.cols, heat.rows, RGBAFormat);
    t.magFilter = LinearFilter;
    t.minFilter = LinearFilter;
    t.needsUpdate = true;
    return t;
  }, [heat]);
  useEffect(() => () => texture?.dispose(), [texture]);
  if (!heat || !texture) return null;
  const w = heat.cols * CELL_M;
  const h = heat.rows * CELL_M;
  const centre: [number, number] = [heat.origin[0] + w / 2, heat.origin[1] + h / 2];
  return (
    <mesh position={toScene(centre, 0.012)} rotation={FLOOR_ROTATION} renderOrder={1}>
      <planeGeometry args={[w, h]} />
      <meshBasicMaterial
        map={texture}
        transparent
        depthWrite={false}
        blending={AdditiveBlending}
        toneMapped={false}
      />
    </mesh>
  );
}
