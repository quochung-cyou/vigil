/**
 * The robot's latest LiDAR scan in the room: a glowing dot at every return
 * (no rays: the hits alone show what the scanner measured), fading until
 * the next scan (about one per second). World frame: the hits stay where
 * the walls are while the robot moves on.
 */
import { useFrame } from '@react-three/fiber';
import { useEffect, useMemo, useRef } from 'react';
import { AdditiveBlending, BufferAttribute, BufferGeometry, Color, PointsMaterial } from 'three';
import type { LidarSpec } from '@/data/contract';
import { latestScan, scanFrames } from '@/data/derive/lidar';
import { useFeedStore } from '@/data/store/feedStore';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { writeSceneVec } from '@/scene/coords';
import { GLOW, PALETTE } from '@/scene/materials/palette';

export function LidarScan3D({ spec }: { spec: LidarSpec }) {
  const feed = useFeedStore((s) => s.feed);
  const range = useFeedStore((s) => s.range);
  // `range` changes whenever the frames do.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const scans = useMemo(() => scanFrames(feed?.frames ?? []), [feed, range]);
  const max = spec.rays;
  const { hits, hitPos } = useMemo(() => {
    const hp = new Float32Array(max * 3);
    const h = new BufferGeometry();
    h.setAttribute('position', new BufferAttribute(hp, 3));
    return { hits: h, hitPos: hp };
  }, [max]);
  const hitMat = useMemo(
    () =>
      new PointsMaterial({
        color: new Color(PALETTE.lidar).multiplyScalar(GLOW.strong),
        size: 3.2,
        sizeAttenuation: false,
        transparent: true,
        blending: AdditiveBlending,
        depthWrite: false,
        toneMapped: false,
      }),
    [],
  );
  const shown = useRef(-1);

  useEffect(() => () => [hits, hitMat].forEach((o) => o.dispose()), [hits, hitMat]);

  useFrame(() => {
    const t = usePlaybackStore.getState().t;
    const scan = latestScan(scans, spec, t, spec.scanIntervalS * 1.5);
    if (!scan) {
      hits.setDrawRange(0, 0);
      return;
    }
    const age = Math.max(0, t - scan.t) / (spec.scanIntervalS * 1.5);
    hitMat.opacity = 1 - age * 0.7;
    if (shown.current === scan.t) return;
    shown.current = scan.t;
    scan.hits.forEach(([x, y, z], i) => {
      writeSceneVec(hitPos, i * 3, x, y, z);
    });
    hits.setDrawRange(0, scan.hits.length);
    (hits.getAttribute('position') as BufferAttribute).needsUpdate = true;
  });

  return (
    <group>
      <points geometry={hits} material={hitMat} frustumCulled={false} renderOrder={3} />
    </group>
  );
}
